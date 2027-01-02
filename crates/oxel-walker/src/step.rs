//! One tick on foot. Every force comes from ground, deck, water, air or weight, which get it back.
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
use oxel_ground::{Contact, Ground, Jet, Location, Underside, foam, swell};
use oxel_systems::{GRAVITY, math::*};
pub(crate) use prepare::Preparation;
#[cfg(test)]
pub(crate) use prepare::Start;
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::LazyLock;

/// Height to the ankle.
const HIGH: f64 = 0.1;
/// Area of a sole for vertical motion, and of its toe for a current (Hoerner 1965).
fn boot_area(velocity: Vec3) -> f64 {
    const TIP: f64 = HIGH * SOLE[1];
    let ahead = len(flat(velocity));
    (TIP * ahead + 2. * AREA * velocity[1].abs()) / norm(velocity).max(1e-9)
}

/// Water in which somebody who stands swims, m, and how deep a swimmer's hips are at first.
const SWIMS: f64 = 1.32;
const AFLOAT: f64 = 0.35;
/// The number of the first sheet of water that people throw. Tyres and hulls are lower.
const LIPS: u32 = 1 << 24;
/// Length and width of the bearing part, m, and how much higher than its middle its edge is.
const BACK: [f64; 2] = [0.5, 0.4];
const ROUND: f64 = 0.05;
/// The lower side of that part. Without it they would leave a print with four corners.
static BACK_SIDE: LazyLock<Underside> = LazyLock::new(|| {
    Underside::new(BACK.map(|s| [-0.5 * s, 0.5 * s]), |ahead, aside| {
        let far = (2. * ahead / BACK[0]).powi(2) + (2. * aside / BACK[1]).powi(2);
        (far <= 1.).then_some([ROUND * far, 0.])
    })
});

/// The ankle over a sole at `at` that is tipped and faces `ahead`.
fn ankle(at: Vec3, pitch: f64, [x, z]: [f64; 2]) -> Vec3 {
    let [up, on] = ankle_over(pitch);
    add(at, [on * x, up, on * z])
}
impl Foot {
    /// Ahead along what it stands on.
    fn forward(&self) -> Vec3 {
        let (ahead, n) = (level(heading(self.yaw)), self.normal);
        unit_or(
            sub(ahead, scale(n, ahead[0] * n[0] + ahead[2] * n[2])),
            ahead,
        )
    }
}
fn limit(v: [f64; 2], most: f64) -> [f64; 2] {
    let d = len(v);
    if d <= most || d == 0. {
        v
    } else {
        v.map(|x| x * most / d)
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
    /// One tick on this ground, `origin` being its zero. Loads go back before it returns.
    pub fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.rebase(origin);
        self.remember_stride();
        self.boot_water = [None; 6];
        self.ease(dt);
        if !std::mem::replace(&mut self.placed, true) {
            let [x, y, z] = self.hip;
            let bed = self.under(ground, [x, y + 2., z], 0.).1;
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
            self.afloat += (f64::from(self.swims()) - self.afloat) * (h / 0.2).min(1.);
            self.grasp(h, ahead);
            self.loosen(h);
        }
        let moved = sub(sub(self.hip, from), scale(self.carried, dt));
        let speed = (len(flat(moved)) / dt).min(10.);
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
        let free = self.fall.is_none() && self.spring.is_none();
        let stands = halts && slow && self.grounded() && free;
        self.halts = (self.halts + if halts { dt / 0.12 } else { -dt / 0.12 }).clamp(0., 1.);
        self.rest = (self.rest + if stands { dt / 2. } else { -dt / 0.4 }).clamp(0., 1.);
        self.idle += dt;
    }

    pub(crate) fn rebase(&mut self, origin: Location) {
        if self.origin == origin {
            return;
        }
        let by = self.origin.relative_to(origin);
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

    /// The highest thing at or below `y` that a sole can stand on, and its deck.
    pub(crate) fn under(&self, ground: &dyn Ground, at: Vec3, ahead: f64) -> (Option<usize>, Bed) {
        let bed = Bed::under(ground, at[0], at[2], self.mass() * self.gravity);
        let mut best = (None, bed);
        for (i, d) in self.decks.iter().enumerate() {
            if let Some((top, normal)) = d.top(at, self.origin, ahead)
                && top > best.1.top
            {
                best = (Some(i), Bed::deck(top, normal));
            }
        }
        best
    }
    /// A boot has this under it.
    fn finds(&self, f: &mut Foot, (deck, bed): (Option<usize>, Bed), ahead: f64) {
        (f.bed, f.seen, f.normal) = (bed, bed.top, bed.normal);
        f.deck = deck.map(|d| (d, self.decks[d].local(f.at, self.origin, ahead)));
    }
    /// Stand on what is under the feet, as deep as it lets them.
    pub(crate) fn settle(&mut self, ground: &dyn Ground, ahead: f64) {
        let weight = 0.25 * self.mass() * self.gravity;
        for i in 0..2 {
            let mut f = self.feet[i];
            let found = self.under(ground, add(f.at, [0., self.habit.step_up, 0.]), ahead);
            f.sink = found.1.depth(weight);
            f.at[1] = found.1.top - f.sink;
            self.finds(&mut f, found, ahead);
            self.feet[i] = f;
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
            let on = self.feet.iter().filter(|f| f.down && f.deck.is_some());
            on.map(|f| f.at[1]).reduce(f64::min)
        };
        if let Some(floor) = deck {
            // Water below the planks neither slows a walker on top nor carries who lies there.
            self.wet.depth = self.wet.depth.min((self.wet.top - floor).max(0.));
        }
        // Who wants to go somewhere swims with the water at the chest, who stands at the neck.
        let was = self.floating;
        let mut deep = match (was, self.intent.go != [0.; 2]) {
            (false, true) => 1.10,
            (true, true) => 0.95,
            (false, false) => SWIMS,
            (true, false) => 1.22,
        };
        // Somebody who lies in the water has the hips at its surface.
        let mut hips = if was { -0.4 } else { deep - 0.1 - STAND };
        if self.fall.is_some() {
            // Arms and legs right them, until their feet get down.
            (deep, hips) = (deep.min(0.95), -0.4);
        }
        let sunk = self.wet.top - self.hip[1] > hips;
        // Who loses their balance there falls first.
        let falls = !was && len(self.sway) > self.habit.lost;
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
            // The surface sinks with the sole, or the ground goes from under it.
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
        let want = len(go);
        let heads = if want > 0.05 {
            go[0].atan2(go[1])
        } else {
            self.yaw
        };
        let facing = self.intent.face.unwrap_or(heads);
        self.aim = facing;
        let load = (self.build.load + self.coat_kg) / self.build.mass;
        if want < 0.02 {
            self.choose_pace([0.; 2]);
            self.way = Way {
                grade: 0.,
                load,
                weight,
                ..self.way
            };
            return;
        }
        let dir = go.map(|v| v / want);
        let there = |far: f64| {
            let [x, z] = along([x, z], dir, far);
            self.under(ground, [x, self.hip[1], z], 0.).1
        };
        // Nobody runs where every step goes in up to the knee, nor into that.
        let next = there(0.75 + 0.6 * norm(self.velocity)).deep;
        let feet = self.feet.iter();
        let deep = feet.fold(next, |d, f| d.max(f.bed.deep).max(f.sink));
        // The slope over one stride, from what the feet would find.
        let [back, here, on] = [-0.35, 0.2, 0.75].map(|far| there(far).floor());
        let halves = [here - back, on - here].map(|rise| rise / 0.55);
        // The edge of something high is no slope. They step off it or onto it.
        let edge = (halves[0] - halves[1]).abs() * 0.55 > self.habit.step_up;
        let grade = if edge {
            halves[usize::from(halves[1].abs() < halves[0].abs())]
        } else {
            0.5 * (halves[0] + halves[1])
        };
        self.way.grade += (grade - self.way.grade) * nears(dt, 0.35);
        (self.way.load, self.way.weight) = (load, weight);
        self.wades = deep > if self.wades { 0.2 } else { 0.3 };
        // Backwards or sideways people walk at two thirds of the pace.
        let ahead = dot2(dir, heading(facing));
        let turned = 0.65 + 0.35 * ahead.max(0.);
        let fast = self.build.run * weight.powf(0.25).min(1.);
        let speed = if self.intent.crouch || self.roof > 0.5 {
            self.stroll(0.8 * want)
        } else if self.intent.run {
            let mut fast = fast;
            if self.run_mode() == effort::Run::Distance && !self.wades && !self.floating {
                fast *= ((self.effort.critical() + 0.07) / self.build.run).min(1.);
            }
            let most = fast * want * if ahead < 0.5 { 0.5 } else { 1. };
            let walks = self.stroll(most.min(self.build.walk * want));
            if self.wades {
                walks
            } else {
                let runs = self.finds_pace(most.max(0.5), |v, way| {
                    self.wind_left.run(v, way, &self.effort)
                });
                walks.max(runs * self.exertion.endurance(&self.effort.tires))
            }
        } else {
            // Short steps where it is slippery, unless in a hurry: 0.46 m at 0.65 m/s with a
            // friction of 0.12 (Hsu et al. 2016). Steps grow with the friction, and the pace with
            // their square.
            let careful = 0.36 + 21. * self.hold * self.hold;
            self.stroll((self.build.walk * want).min(careful))
        };
        // Nobody wades faster than they can lean against the water that does not go with them.
        let against = dot2(dir, self.wet.flow).min(0.);
        let (body, all, depth) = (self.build.mass, self.mass(), self.wet.depth);
        let wades = water::wade(body, all, depth, self.gravity, &self.water_body) + against;
        self.choose_pace(dir.map(|d| d * (speed * turned).min(wades.max(0.2))));
    }

    /// What the ground takes belongs to a step, and `way` has it per metre at the pace they chose.
    fn choose_pace(&mut self, wish: [f64; 2]) {
        let [was, now] = [self.wish, wish].map(|v| self.covers(len(v)));
        self.way.drag *= was / now;
        self.wish = wish;
    }

    fn covers(&self, pace: f64) -> f64 {
        covers(pace, self.way.weight, self.intent.run)
    }

    /// The fastest pace up to `most` that `fits` still allows for the cost of the last steps.
    fn finds_pace(&self, most: f64, fits: impl Fn(f64, Way) -> f64) -> f64 {
        let step = self.way.drag * self.covers(len(self.wish));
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
        self.finds_pace(most, |v, way| effort::stroll(v, way, &self.effort))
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
        let (speed, want) = (len(rel), len(self.wish));
        let quick = speed.max(want);
        let from = if self.run { 0.9 } else { 1.05 };
        // Whoever still comes along too fast for a walk keeps running until they are slower.
        let slows = (self.wades || self.intent.crouch || self.roof > 0.5)
            && speed < 1.3 * walk_to_run(weight);
        self.run = quick > walk_to_run(weight) * from && !slows;
        // Something is in the way of whoever wants to go on and does not.
        let on = dot2(rel, self.wish) / want.max(1e-9);
        self.prepare(rel, speed, h);
        let held = want > 0.3 && on >= -0.1 && speed < 0.35 * want;
        self.held = (self.held + if held { h } else { -2. * h }).clamp(0., 0.6);
        let gait = if self.run {
            Gait::run(speed.max(want.min(2.)), weight, self.intent.run).braking(self.prep.braking)
        } else {
            let least = if want > 0.02 { 0.25 } else { 0.9 };
            Gait::walk((0.5 * (speed + want)).max(least), weight)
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
        let outer = flat(add(blow, wade));
        let pushed = len(outer) / m;
        if down != [false; 2] {
            let share = self.shares(gait, walks);
            let up = self.push_up(gait, share, speed, h);
            let ask = self.ask(rel, speed);
            let (mut hold, mut bore) = (0., 0.);
            let onward = self.wish.map(|w| w / want.max(1e-9));
            // A foot that still sinks leaves the rest to the other one.
            let bears = |f: Foot| if f.down { f.bed.bears(f.sink) } else { 0. };
            let bears = self.feet.map(bears);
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
                let trust = self.habit.margin * self.hold;
                let want = limit(free, trust * load * (1. - self.leant));
                // What wind and water push with and the feet cannot hold.
                let beyond = (pushed / g.max(0.1) - trust).max(0.) * load / m;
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
                let held = scale(tangent, (most / need).min(1.));
                push[i] = add(scale(f.normal, n), held);
                // A little less than they counted on goes unnoticed.
                let trips = smooth((need / most.max(1e-9) - 1.1) / 0.3);
                // Heels that slide ahead are what throws people (Redfern et al. 2001).
                let mut miss = [0, 1].map(|k| want[k] - push[i][2 * k]);
                let pushing_off = dot2(miss, onward).max(0.);
                for k in 0..2 {
                    miss[k] -= 0.75 * pushing_off * onward[k];
                    short[k] += trips * miss[k] / m + lost[k];
                }
                // A sole that does not hold runs away from the body.
                let mut slide = [0.; 3];
                if slips {
                    let v = level([rel[0] - self.wish[0], rel[1] - self.wish[1]]);
                    let v = sub(v, scale(f.normal, dot(v, f.normal)));
                    if dot(v, held) < 0. {
                        // Unloaded before it goes faster (0.5 to 2 m/s, Redfern et al. 2001).
                        slide = scale(v, (2. / norm(v)).min(1.));
                    }
                }
                let f = &mut self.feet[i];
                (f.load, f.push) = (n, push[i]);
                f.slip = add(f.slip, scale(sub(slide, f.slip), (h / 0.02).min(1.)));
                f.at = add(f.at, scale(f.slip, h));
            }
            // They remember the steps that bore their weight.
            self.hold += (hold - self.hold * bore) / (m * g.max(0.1)) * (h / 0.3).min(1.);
        }

        // Hands and feet push them off the top of what is no floor, no longer than weight needs.
        let hangs = down == [false; 2] && (self.velocity[1] - self.carried[1]).abs() < 0.6;
        self.perched = if hangs { self.perched + h } else { 0. };
        if self.perched > 0.1 + 1.2 / g.max(0.1) && want > 0.02 {
            let more = [0, 1].map(|k| (self.wish[k] - rel[k]).clamp(-3. * h, 3. * h));
            let push = level(more.map(|v| v * m));
            self.velocity = add(self.velocity, scale(push, 1. / m));
            self.books.feet = add(self.books.feet, push);
            let top = self.under(ground, self.hip, ahead).1.top;
            self.lay([self.hip[0], top, self.hip[2]], Y, scale(push, -1.));
        }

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
        let lifted = water::lift(self.build.mass, water::sunk(wet), g, &self.water_body);
        let feet = add(add(push[0], push[1]), self.vault(ahead, h));
        let mut total = add(add(feet, blow), wade);
        total[1] = total[1] + lifted - m * g;
        self.velocity = add(self.velocity, scale(total, h / m));
        self.hip = add(self.hip, scale(self.velocity, h));
        for (i, &force) in push.iter().enumerate() {
            self.book(i, force, ahead, h);
            if let Some((d, _)) = self.feet[i].deck
                && self.feet[i].slip != [0.; 3]
            {
                let mut f = self.feet[i];
                let over = add(f.at, [0., 0.05, 0.]);
                if self.decks[d].top(over, self.origin, ahead).is_some() {
                    f.deck = Some((d, self.decks[d].local(f.at, self.origin, ahead)));
                } else if let found @ (Some(_), bed) = self.under(ground, over, ahead)
                    && (bed.top - f.at[1]).abs() < 0.08
                {
                    f.at[1] = bed.top;
                    self.finds(&mut f, found, ahead);
                } else {
                    self.leave(i);
                    continue;
                }
                self.feet[i] = f;
            }
        }
        self.books.wind = add(self.books.wind, scale(blow, h));
        self.books.water = add(self.books.water, scale(add(wade, [0., lifted, 0.]), h));
        self.books.weight = add(self.books.weight, [0., -m * g * h, 0.]);
        self.stirred = sub(self.stirred, scale(wade, h));

        // What the feet could not give tips the body. Feet bring the weight back within reach.
        let omega = (g.max(0.2) / STAND).sqrt();
        let grounded = down != [false; 2];
        // Carried along, the feet are behind. 1.5: fall in 0.35 m at 2.4 m/s (Jonkman and
        // Penning-Rowsell 2008).
        let (blew, waded, _) = self.forces(self.carried);
        let force = flat(add(blew, waded));
        let way = force.map(|f| f / len(force).max(1e-9));
        let more = dot2(rel, way) - dot2(self.wish, way).max(0.);
        let swept = way.map(|w| w * 1.5 * smooth(pushed / 2.) * more.max(0.) / omega);
        let [left, _, ahead_of] = self.coat_first;
        let coat = side(self.yaw, 0).map(|v| left * v);
        let coat = along(coat, heading(self.yaw), ahead_of);
        let mut out = [0.; 2];
        for k in 0..2 {
            let turn = 1.3 * blow[2 * k] + 0.5 * wet * wade[2 * k];
            let lean = turn / (m * g - lifted).max(0.15 * m * g) + swept[k] + coat[k] / m;
            self.tip[k] = if grounded { lean } else { 0. };
            out[k] = self.sway[k] + self.tip[k];
        }
        let back = [0, 1].map(|k| 2.5 * self.sway[k] + self.tip[k]);
        let back = limit(back, self.habit.catch);
        if grounded {
            for k in 0..2 {
                self.sway[k] += (omega * (out[k] - back[k]) + short[k] / omega) * h;
            }
        }
        let a = scale(total, 1. / m);
        for k in 0..2 {
            self.pull[k] += (a[2 * k] - self.pull[k]) * (h / 0.15).min(1.);
        }
        let brace_s = (h / self.reach.brace_tau.max(h)).min(1.);
        for k in 0..2 {
            self.brace_now[k] += (self.brace[k] - self.brace_now[k]) * brace_s;
        }
        let off = len(self.sway);
        // The legs gave way. Snow and mud that they sink into are no floor yet.
        let (floor, deck) = if grounded {
            (self.level, None)
        } else {
            let (deck, bed) = self.under(ground, self.hip, ahead);
            (bed.floor(), deck)
        };
        let deep = self.hip[1] < floor + 0.28 && self.velocity[1] < 0.;
        // Legs that could not arrest this drop start to break the fall in the air.
        let over = !grounded && self.wet.depth < 0.35 && {
            let descent = deck.map_or(0., |i| {
                self.decks[i].velocity_at(self.hip, self.origin, ahead)[1]
            }) - self.velocity[1];
            let left = (STAND - self.habit.squat).max(0.);
            let drop = (self.hip[1] - floor - STAND).max(0.);
            let needed = m * (0.5 * descent * descent + g * (drop + left));
            descent > 0.6 && needed > self.build.legs * left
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
        let on = self.feet.iter().filter(|f| f.down);
        if let Some(f) = on.min_by(|a, b| a.time.total_cmp(&b.time)) {
            self.carried = match f.deck {
                Some((d, _)) => self.decks[d].velocity_at(f.at, self.origin, ahead),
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
        let v = self.moves();
        let (way, speed) = (v[0].atan2(v[1]), len(v));
        if self.intent.face.is_none() {
            if speed <= 2. {
                return self.aim;
            }
            // Legs only run ahead. A runner who turns leans into a bend.
            let free = PI - (PI - 0.5) * smooth((speed - 2.) / 1.5);
            return way + self.prep.angle(way, self.aim).clamp(-free, free);
        }
        // Who looks elsewhere turns only chest and head, else the legs would cross.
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
        let whole = match self.hip_turn {
            Some([low, high]) => whole.clamp(low, high),
            None => whole,
        };
        // Nobody turns a run on the spot.
        let rate = self.habit.turns * (1. + 0.1 * speed) / (1. + 0.35 * speed);
        let mut by = (whole * (10. * h).min(1.)).clamp(-rate * h, rate * h);
        if !self.floating && self.intent.face.is_none() && self.wish != [0.; 2] {
            // Give head and shoulders a lead before the hips follow.
            by *= smooth((self.prep.since - 0.055) / 0.06);
        }
        // The hips turn over a standing foot as far as a hip lets them, then it goes along on its
        // ball.
        let going = self.wish != [0.; 2];
        let mut spins = [0.; 2];
        if !self.floating && self.fall.is_none() {
            for i in 0..2 {
                let f = &self.feet[i];
                if !f.down || self.run && !going {
                    continue;
                }
                let over = SIGN[i] * between(f.yaw, self.yaw + by);
                let past =
                    (over - self.habit.twist_in).max(0.) + (over + self.habit.twist_out).min(0.);
                let back = SIGN[i] * past;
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
        // Nor do they turn away from a foot until it stands on the wrong side of them.
        for (i, f) in self.feet.iter().enumerate().filter(|(_, f)| f.down) {
            let off = self.off_hips(f.at);
            let own = |yaw: f64| dot2(off, side(yaw, i));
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
        let again = self.intent.jump && !self.jumped;
        self.asked = if again { 0. } else { self.asked + h };
        self.jumped = self.intent.jump;
        let ready = self.spring.is_none() && self.grounded() && !self.hard;
        if self.asked < self.habit.waits && ready {
            self.asked = f64::INFINITY;
            let running = len(flat(self.velocity)) > 1.8;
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
                // Legs push less the faster they stretch: 0.35 m on Earth (Koivunen et al. 2026)
                // and 8 times that on the Moon (Spady and Krasnow 1966).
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
        let pitch = self.tips(&self.feet[i], i);
        let f = &mut self.feet[i];
        if !f.down {
            return;
        }
        // Out of a hole foot and shin rise by its depth, the thigh by a third (de Leva 1996).
        self.crushed += 0.10 * self.build.mass * self.gravity * f.sink;
        *f = Foot {
            down: false,
            time: 0.,
            from: f.at,
            trail: sub(f.at, self.hip),
            from_yaw: f.yaw,
            pitch,
            from_pitch: pitch,
            gone: 0.,
            load: 0.,
            deck: None,
            ..*f
        };
    }

    fn lift(&mut self, gait: Gait, moving: bool) {
        // Who lands in full career runs on. Others first catch themselves with both legs.
        let falls = self.velocity[1] - self.carried[1] < -0.6;
        if self.spring.is_some() || self.hard && (!moving || falls) {
            return;
        }
        let away = self.feet.map(|f| len(self.off_hips(f.at)));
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
            let bears = newer.bed.bears(newer.sink);
            let sinks = since < 0.5 && bears < 0.8 * self.mass() * self.gravity;
            // Until the new foot bears them the old one stays and the hips come down to it.
            let slow = 1. - smooth(len(self.moves()) - 1.3);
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
    /// How far a boot is from its mark, with what it is turned too far.
    fn mark_gap(&self, i: usize, to: [f64; 2], facing: f64) -> f64 {
        let f = &self.feet[i];
        let turned = 0.25 * (between(f.yaw, facing).abs() - 0.35).max(0.);
        (f.at[0] - to[0]).hypot(f.at[2] - to[1]) + turned
    }

    /// Both soles at rest on the marks in the requested direction.
    pub fn planted(&self, marks: [Location; 2], facing: f64) -> bool {
        marks.into_iter().enumerate().all(|(i, mark)| {
            let mark = flat(mark.relative_to(self.origin));
            let f = &self.feet[i];
            f.down
                && norm(f.slip) < self.habit.working_speed
                && self.mark_gap(i, mark, facing) <= self.habit.working_gap
        })
    }

    /// The foot that has yet to close the stride of somebody who stands: the one farther from the
    /// body.
    fn apart(&self) -> Option<usize> {
        let off = self.feet.map(|f| self.off_hips(f.at));
        let gaps = [0, 1].map(|i| self.mark_gap(i, self.beside(i), self.aim));
        // The one that points or is farther off, or else the one behind: nobody steps back.
        let ahead = heading(self.yaw);
        let moves = self.moves();
        let way = [0, 1].map(|k| moves[k] + 0.1 * ahead[k]);
        let long = len(way).max(1e-9);
        let late = [0, 1].map(|i| gaps[i] + 0.1 * len(off[i]) - 0.04 * dot2(off[i], way) / long);
        let last = usize::from(late[1] > late[0]);
        if self.stance.is_some() {
            // A planted rear foot can score higher than a front foot still on its way.
            let mut feet = [last, 1 - last].into_iter();
            return feet.find(|&i| gaps[i] > self.habit.working_gap);
        }
        (gaps[last] > self.habit.apart || len(off[last]) > 0.3).then_some(last)
    }
    /// The place of a foot next to the other one.
    fn beside(&self, i: usize) -> [f64; 2] {
        if let Some(marks) = self.stance {
            return flat(marks[i].relative_to(self.origin));
        }
        let other = flat(self.feet[1 - i].at);
        along(other, side(self.yaw, i), self.habit.beside)
    }

    /// Whether a foot in the air may close the stride: 1 until the body passes the other foot, 0
    /// from 6 cm.
    fn leads(&self, i: usize) -> f64 {
        let way = flat(sub(self.hip, self.feet[i].from));
        let behind = dot2(flat(sub(self.hip, self.feet[1 - i].at)), way);
        (1. - behind / len(way).max(0.1) / 0.06).clamp(0., 1.)
    }

    /// The foot that goes first: the one behind, or the one on the side to go to.
    fn behind(&self) -> usize {
        let way = if len(self.wish) > 0.02 {
            self.wish
        } else {
            let omega = (self.gravity.max(0.2) / STAND).sqrt();
            along(self.moves(), self.sway, omega)
        };
        let lag = |i: usize| {
            let behind = dot2(flat(sub(self.hip, self.feet[i].at)), way);
            behind + 0.2 * dot2(side(self.yaw, i), way)
        };
        usize::from(lag(1) >= lag(0))
    }

    /// Move the feet that are in the air, and put them down.
    fn swing(&mut self, ground: &dyn Ground, gait: Gait, rel: [f64; 2], ahead: f64, h: f64) {
        let (speed, want) = (len(rel), len(self.wish));
        let airborne = !self.grounded();
        for i in 0..2 {
            if self.feet[i].down {
                continue;
            }
            let mut f = self.feet[i];
            let own = side(self.yaw, i);
            // The short step that closes a stride takes less.
            let way = flat(sub(add(self.hip, level(own.map(|v| HALF * v))), f.from));
            let short = self.halts * (1. - len(way) / 0.4).clamp(0., 1.);
            let whole = (2. * gait.step - gait.contact).max(0.16);
            // Late or falling over: hurry.
            let falls = (len(self.sway) / self.habit.lost).min(1.);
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

            // Land so that the body passes over the foot in the middle of its time on the ground.
            // Runners like to put their feet on one line (Arellano and Kram 2011).
            let (wide, front) = if self.run {
                (1.3 - 0.8 * smooth(speed / 3.), self.habit.front_run)
            } else {
                (1., self.habit.front)
            };
            let outside = self.prep.pivot * SIGN[i] < 0.;
            let plant = 0.095 * self.prep.braking * f64::from(outside);
            let mut out = own.map(|v| v * (wide * HALF + plant));
            let goes = speed > 0.1 || want > 0.02;
            let mut half = front * gait.contact * f64::from(goes);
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
            // Feet do not cross sideways, but a braking plant still reaches ahead.
            if dot2(to, out) < 0. {
                let relief = if self.run { 0.65 } else { 0. } * self.prep.braking;
                let c = 0.75 * (1. - relief) * dot2(to, own);
                to = [0, 1].map(|k| to[k] - c * own[k]);
            }
            // So far from the hips as they will be when it lands.
            let to = limit(to, if self.run { 0.6 } else { 0.72 });
            let to = [0, 1].map(|k| to[k] + (rel[k] + self.carried[2 * k]) * left);
            let hip = flat(self.hip);
            let part = |share: f64| [0, 1].map(|k| hip[k] + share * to[k] + out[k]);
            let mut aim = part(1.);
            // Who stops closes the stride, as long as the body has not left the foot behind.
            let next = self.feet[1 - i];
            if next.down {
                let off = len(self.off_hips(next.at));
                let closes = self.halts
                    * self.leads(i)
                    * (1. - speed / self.habit.stands).clamp(0., 1.)
                    * ((0.4 - off) / 0.1).clamp(0., 1.);
                let beside = self.beside(i);
                let waits = speed < self.habit.stands && want < self.habit.working_speed;
                aim = if self.stance.is_some() && waits {
                    // The ground and the reach of the leg decide the landing.
                    beside
                } else {
                    mixes(aim, beside, closes)
                };
            }
            // Nor does a foot come down on the other one or behind it.
            let beside = |aim: [f64; 2]| {
                let apart = dot2([aim[0] - next.at[0], aim[1] - next.at[2]], own);
                let close = next.down && (!self.run || speed < 2.);
                along(aim, own, (1.8 * HALF - apart).max(0.) * f64::from(close))
            };
            aim = beside(aim);
            // Tuck a knee up to the lip under the hand, only on the way up to it.
            let rises = airborne || self.spring.is_some_and(|s| s.speed > 0.);
            let lip = self.lip(ahead).filter(|_| rises);
            let highest = (self.level + self.habit.step_up)
                .max(lip.map_or(f64::NEG_INFINITY, |at| at[1] + 0.002));
            let find = |[x, z]: [f64; 2]| self.under(ground, [x, highest + 0.35, z], ahead);
            let mut spot = find(aim);
            // Too high to step on: come closer.
            for share in [0.6, 0.25, 0.] {
                if spot.1.floor() <= highest {
                    break;
                }
                aim = part(share);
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
                    let next = along(aim, dir, off);
                    let other = find(next);
                    if other.1.floor() <= highest && good(&other.1, off) > good(&spot.1, 0.) {
                        spot = other;
                        aim = next;
                    }
                }
            }
            // Out of reach: put it down closer, where the leg is long enough.
            let to = [0, 1].map(|k| aim[k] - hip[k]);
            let far = len(to);
            let tall = self.hip[1] - spot.1.top;
            let near = span(tall);
            // A runner comes down onto the leg in front and does not cut the flight short.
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
                aim = beside([0, 1].map(|k| hip[k] + to[k] * near / far));
                spot = find(aim);
            }

            // The hips go on until it lands. Out of reach, the foot stays over its place.
            let then = [0, 1].map(|k| aim[k] - hip[k] - (rel[k] + self.carried[2 * k]) * left);
            let long = reach(len(then));
            let goal = spot.1.top.max(self.hip[1] - long);
            let lands = self.lands_in(gait, i, left / hurry, goal);
            f.gone += (1. - f.gone) * (h / lands.max(h)).min(1.);
            self.carry(&mut f, i, [aim[0], goal, aim[1]], lands, h);
            (f.part, f.meets) = (s, spot.1.floor() + long);
            f.normal = Y;
            // After a jump a runner comes down on one foot, that which left first.
            let second = !first && !next.down && speed > 1.5;
            let lands = if self.run || airborne {
                s > 0.45 && drops
            } else {
                s >= 1.
            };
            // It comes down where it is, if something kept it from its place.
            let off = len([f.at[0] - aim[0], f.at[2] - aim[1]]);
            let late = airborne || f.time > whole + 0.1;
            if off > 0.03 && late {
                aim = flat(f.at);
                spot = find(aim);
            }
            let floor = spot.1.top;
            let hang = self.hip[1] - reach(len([aim[0] - hip[0], aim[1] - hip[1]]));
            let high = if self.run { 0.03 } else { 0.012 };
            let there = (off < 0.03 || late && spot.1.floor() <= highest) && f.at[1] < floor + high;
            if lands && there && !early && !second && floor >= hang - 0.008 {
                if off > 0. {
                    let here = find(flat(f.at));
                    if here.1.floor() <= highest && f.at[1] < here.1.top + high {
                        (aim, spot) = (flat(f.at), here);
                    }
                }
                f.at = [aim[0], spot.1.top, aim[1]];
                (f.down, f.time) = (true, 0.);
                (f.sink, f.slip, f.load, f.asks) = (0., [0.; 3], 0., 0.);
                self.finds(&mut f, spot, ahead);
                if airborne {
                    self.level = spot.1.floor().min(self.hip[1] - self.habit.squat);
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
        let goes = self.prep.first.is_none() && (want > 0.02 || speed > 0.3);
        for i in 0..2 {
            let mut f = self.feet[i];
            if !f.down {
                continue;
            }
            let (next, soon) = if let Some(s) = self.spring.filter(|s| s.speed > 0.) {
                // Over the toes at the end of a jump's push.
                (0.95 * smooth(2. * s.time / s.push - 0.9), 0.008)
            } else if goes {
                let part = f.time / gait.contact;
                let flat = self.strike_angle() * (1. - smooth(part / 0.34));
                let stands = stride::along(&self.limbs.mix, part, |g| &g.stands);
                (stands + flat, 0.03)
            } else {
                (0., 0.03)
            };
            f.pitch += (next - f.pitch) * nears(h, soon);
            if goes {
                f.pitch += (self.tips(&f, i) - f.pitch).clamp(-30. * h, 30. * h);
            }
            self.feet[i].pitch = f.pitch;
            if f.deck.is_some() {
                continue;
            }
            let f = &mut self.feet[i];
            // Somebody who stands does so on the whole sole.
            let part = if want > 0.02 || speed > 0.1 { 1. } else { 0.5 };
            // A runner's foot comes down faster, and no body falls past its own foot.
            let falls = (self.carried[1] - self.velocity[1]).max(0.);
            let quick = (1.2 + 0.6 * (speed - 2.).max(0.) + falls) * h;
            let more = (f.bed.depth(part * f.asks) - f.sink).clamp(0., quick);
            f.sink += more;
            self.crushed += more * f.load;
            let y = f.bed.top - f.sink;
            f.at[1] = y.min(if norm(f.slip) > 0.05 { y } else { f.at[1] });
            f.normal = f.bed.normal;
        }
    }

    /// How far a standing foot tips onto its ball or its heel, as the leg is too short.
    fn tips(&self, f: &Foot, i: usize) -> f64 {
        let (hip, ahead) = (self.joint(i), heading(f.yaw));
        let toward = tips_toward(f.pitch);
        let mut pitch = f.pitch;
        for _ in 0..3 {
            let lacks = norm(sub(ankle(f.at, pitch, ahead), hip)) - 0.998 * LEG;
            if lacks <= 0. {
                break;
            }
            pitch = (pitch + toward * lacks / 0.15).clamp(f.pitch.min(-0.6), f.pitch.max(TIPTOE));
        }
        pitch
    }
    /// The joint between hip and thigh.
    fn joint(&self, i: usize) -> Vec3 {
        add(self.hip, level(side(self.yaw, i).map(|v| 0.11 * v)))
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

    /// The boot arrives flatter at speed. Changes of speed and way call for the ball.
    fn strike_angle(&self) -> f64 {
        let v = self.moves();
        let change = len([v[0] - self.wish[0], v[1] - self.wish[1]]);
        let pace = len(v).max(len(self.wish));
        -0.065 * self.limbs.mix[2] * smooth((4.4 - pace) / 1.35) * smooth(1. - change / 2.)
    }

    /// Move a foot through the air as people do, to a place where it lands in `soon` seconds.
    fn carry(&self, f: &mut Foot, i: usize, goal: Vec3, soon: f64, h: f64) {
        let (at, pitch, yaw) = (f.at, f.pitch, f.yaw);
        let (gaits, own) = (&self.limbs.mix, side(self.yaw, i));
        // The foot already points to where the body turns.
        let turns = self.prep.angle(self.yaw, self.hips_aim()).clamp(-0.6, 0.6);
        let part = f.gone;
        let still = 1. - gaits.iter().sum::<f64>().min(1.);
        let faces = self.yaw + SIGN[i] * self.habit.toe_out + turns * (0.4 + 0.6 * still);
        f.yaw = f.from_yaw + between(f.from_yaw, faces) * smooth(part);
        let ahead = heading(f.yaw);
        let to = if self.grounded() || self.run {
            let strike = self.strike_angle();
            let tips = |part: f64| {
                stride::along(gaits, part, |g| &g.tips) + strike * smooth((part - 0.72) / 0.28)
            };
            let late = 1. - part;
            f.pitch = tips(part) + (f.from_pitch - tips(0.)) * late * late;
            // Up first and then forward, by as much as the foot is stuck.
            let slow = 0.25 * (f.sink / 0.3).min(1.);
            let from = ankle(f.from, f.from_pitch, heading(f.from_yaw));
            let to = ankle(goal, tips(1.), ahead);
            // How it swings under the hips changes little with the length of the stride.
            let size = len(flat(sub(to, from))) / stride::long(gaits);
            let on = ((part - slow) / (1. - slow)).max(0.);
            let on = on + (stride::along(gaits, on, |g| &g.along) - on) * size.max(1.).powf(-0.7);
            // Higher ground is reached early, lower ground late.
            let climb = goal[1] - f.from[1];
            let late_by = if climb > 0. { 0. } else { 0.6 };
            let step = climb * smooth(1.6 * part - late_by);
            let tires = 0.12 * self.sprint() - 0.12 * gaits[2] * (1. - self.stamina());
            let lift = 1. + tires * smooth((0.80 - part) / 0.24);
            let rise = stride::along(gaits, part, |g| &g.rise);
            let rise = rise * size.clamp(0.1, 1.7).sqrt() * lift;
            // The way out of its hole, where the next place does not lead up as far anyway.
            let stuck = 0.9 * f.sink * (PI * part).sin().max(0.).powf(0.8);
            let stuck = (stuck - step.max(0.)).max(0.);
            let over = (from[1] - f.from[1]) * late + (to[1] - goal[1]) * part;
            let mut at = mixes(from, to, on);
            at[1] = f.from[1] + step + over + rise.hypot(stuck);
            // Around the leg that stands, not through it.
            let other = &self.feet[1 - i];
            if other.down {
                let off = flat(sub(at, other.at));
                let on = dot2(off, heading(self.yaw)) + BEHIND;
                let near = smooth(1.5 - on.abs() / 0.2) * (PI * part).sin().max(0.).sqrt();
                let lacks = (self.habit.past - dot2(off, own)).clamp(0., 0.35) * near;
                at = add(at, level(own.map(|v| lacks * v)));
            }
            at
        } else {
            // A jump: the legs hang, one ahead of the other, and stretch for the ground.
            let near = smooth(1. - soon / 0.28);
            let begun = smooth(f.time / 0.2);
            let start = ankle(f.trail, f.from_pitch, heading(f.from_yaw));
            let fore = if i == 0 { 0.05 } else { -0.10 };
            let hangs = along(own.map(|v| 0.10 * v), heading(self.yaw), fore);
            let hangs = [hangs[0], -LEG + 0.09, hangs[1]];
            f.pitch = f.from_pitch + (0.65 * (1. - near) + 0.12 - f.from_pitch) * begun;
            let to = sub(ankle(goal, f.pitch, ahead), self.hip);
            add(self.hip, mixes(mixes(start, hangs, begun), to, near))
        };
        // Whatever changes about the goal, the foot goes there from where it is.
        let at = self.swings(ankle(at, pitch, heading(yaw)), to, i, h);
        f.pitch = pitch + (f.pitch - pitch).clamp(-30. * h, 30. * h);
        f.yaw = yaw + between(yaw, f.yaw).clamp(-20. * h, 20. * h);
        f.at = sub(at, ankle([0.; 3], f.pitch, heading(f.yaw)));
    }

    /// The ankle of a free foot from `was` on its way `to`, no faster than a leg and around the
    /// other.
    fn swings(&self, was: Vec3, to: Vec3, i: usize, h: f64) -> Vec3 {
        let most = (self.habit.leg + 1.3 * len(self.moves())) * h;
        // It hangs on the hips.
        let was = add(was, scale(self.velocity, h));
        let way = sub(to, was);
        let mut at = add(was, scale(way, (most / norm(way).max(1e-9)).min(1.)));
        // Nor farther than the leg, nor nearer than a knee bent by 130 degrees.
        let hip = self.joint(i);
        let leg = sub(at, hip);
        let folded = FOLDED.min(norm(sub(was, hip)));
        let long = norm(leg).max(1e-9);
        at = add(hip, scale(leg, long.clamp(folded, 0.998 * LEG) / long));

        let other = &self.feet[1 - i];
        let stands = ankle(other.at, other.pitch, heading(other.yaw));
        // The leg goes from there to its hip.
        let leg = sub(self.joint(1 - i), stands);
        let high = ((at[1] - stands[1]) / leg[1].max(0.3)).clamp(0., 0.6);
        let stands = add(stands, scale(leg, high));
        let seen = |v: Vec3| flat(sub(v, stands));
        let room = 0.8 * self.habit.past;
        let off = seen(at);
        let far = len(off);
        if far >= room {
            return at;
        }
        let out = if far > 0.01 {
            off.map(|v| v / far)
        } else {
            side(self.yaw, i)
        };
        // What blocks the leg it passes on its own side, else the short way round.
        let across = [-out[1], out[0]];
        let round = |v: [f64; 2]| dot2(v, across).atan2(dot2(v, out));
        let (turn, own) = (round(seen(to)), round(side(self.yaw, i)));
        let passes = turn.abs() > 0.4 * PI && own.abs() > 0.3;
        let sign = if passes { own } else { turn }.signum();
        let from = seen(was);
        let gone = len([room * out[0] - from[0], room * out[1] - from[1]]);
        let angle = ((most - gone).max(0.) / room).min(turn.abs());
        let (sin, cos) = angle.sin_cos();
        let round = [0, 1].map(|k| room * (cos * out[k] + sign * sin * across[k]));
        // Whoever stood closer than that before does not jump out either.
        let step = [round[0] - from[0], round[1] - from[1]];
        let share = (most / len(step).max(1e-9)).min(1.);
        (at[0], at[2]) = (was[0] + share * step[0], was[2] + share * step[1]);
        at
    }

    /// How the load is split between the feet on the ground.
    fn shares(&self, gait: Gait, moving: bool) -> [f64; 2] {
        let [a, b] = &self.feet;
        if !(a.down && b.down) {
            return [f64::from(a.down), f64::from(b.down)];
        }
        if let Some(start) = self.prep.first {
            return start.shares(self.run);
        }
        if moving && self.spring.is_none() && a.time != b.time && a.time.min(b.time) < 0.5 {
            let fresh = smooth(a.time.min(b.time) / (gait.contact - gait.step).max(0.05));
            let mut both = [1. - fresh; 2];
            both[usize::from(b.time < a.time)] = fresh;
            return both;
        }
        let line = flat(sub(b.at, a.at));
        let t = dot2(flat(sub(self.hip, a.at)), line) / dot2(line, line).max(1e-6);
        let t = t.clamp(0., 1.);
        [1. - t, t]
    }

    /// From the nearest point of a sole to the hips, across the ground.
    fn lever(&self, f: &Foot) -> [f64; 2] {
        let (d, [fx, fz]) = (flat(sub(self.hip, f.at)), heading(f.yaw));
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
        let floors = self.feet.map(|f| match f.deck {
            Some(_) => f.at[1],
            None => f.at[1].min(f.bed.floor()),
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
            let (sin, cos) = (PI * (time / whole).min(1.)).sin_cos();
            let left = (whole - time).max(0.);
            m * (to - v + g * left) * PI / whole / (1. + cos).max(0.05) * sin
        };
        if let Some(s) = self.spring
            && s.speed > 0.
        {
            return kick(s.time, s.push, s.speed).clamp(0., self.build.legs * 1.1);
        }
        let crouch = if self.heave.is_some() {
            self.limbs.stoop[0].max(0.)
        } else {
            (self.limbs.crouches() + self.brace_dip()).clamp(0., 1.)
        };
        let crouch = SQUAT * crouch;
        // Lower the centre of mass on the approach to a stop or a cut.
        let braking = 0.06 * self.prep.braking;
        if self.run && !both && !self.hard && self.spring.is_none() {
            let mut feet = self.feet.iter();
            let f = feet.find(|f| f.down).expect("a foot is on the ground");
            // Come back up to the usual height if the last steps were low.
            let part = (PI * f.time / gait.contact).sin();
            let low = (floor + reach(self.habit.front_run * gait.contact * speed)
                - 0.05 * part
                - braking
                - self.hip[1])
                .clamp(-0.1, 0.2);
            let brakes = self.prep.braking > 0.05 || self.prep.launch > 0.;
            let rate = if low < 0. && brakes {
                low / gait.step.max(0.28)
            } else {
                low / (gait.step - gait.contact).max(0.08)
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
        // The hips rise by 2.7 cm at 0.7 m/s and 4.8 cm at 1.6 m/s (Orendurff et al. 2004).
        let rise = (0.004 + 0.0325 * speed) * smooth(speed / 0.4) * (1. - 2. * crouch);
        let low = STAND.min(reach(self.habit.front * gait.contact * speed) + rise) - rise;
        let down = self.feet.iter().filter(|f| f.down);
        let since = down.map(|f| f.time).fold(f64::MAX, f64::min);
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
            let d = self.off_hips(f.at);
            let far = len(d);
            let front = dot2(d, flat(self.velocity)) > 0.;
            let most = f.at[1] + if front { reach(far) } else { reach_back(far) } + 0.01;
            reaches = reaches.min(most);
            to = to.min(most);
        }
        let half = if to < usual { 0. } else { 0.5 * rise };
        let wave = [half * quick * sin, half * quick * quick * cos];
        let mut a = wave[1] + 200. * (to - self.hip[1]) + 24. * (rate + wave[0] - v);
        // Nobody comes up so fast that they leave the ground at the top.
        let up = (to - self.hip[1]).max(0.);
        let slack = 0.3 + wave[0].abs() + rate.max(0.);
        a = a.min(((0.6 * g * up).sqrt() + slack - v) / 0.02);
        // Nor drops onto the next step. Legs that are too short do not push.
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
        let stops = if both { 0.12 } else { 0.04 };
        let stands =
            len(self.wish) < 0.02 && speed < self.habit.stands && self.prep.braking < stops;
        let soon = if stands { 0.08 } else { 0.12 };
        let wish = if stands { self.gather() } else { self.wish };
        let mut a = [0, 1].map(|k| (wish[k] - self.drift[k] - rel[k]) / soon);
        // Hold against wind and water, which the legs feel.
        let (blow, wade, _) = self.around();
        a[0] -= (blow[0] + wade[0]) / self.mass();
        a[1] -= (blow[2] + wade[2]) / self.mass();
        let launching = self.run && (self.prep.first.is_some() || self.prep.launch > 0.);
        let most = self.build.drive * if launching { 1.22 } else { 1. };
        let top = self.build.fades.max(self.build.run);
        if speed > 0.1 {
            let dir = rel.map(|v| v / speed);
            let on = dot2(a, dir);
            // The first steps lean into the run and lose less of the push.
            let loses = if launching {
                0.7
            } else if self.prep.first.is_some() {
                0.
            } else {
                1.
            };
            let room = most * (1. - loses * speed / top).max(0.);
            if on > room {
                a = along(a, dir, room - on);
            }
            let brake = self.stops(speed);
            if on < -brake {
                a = along(a, dir, -(brake + on));
            }
        }
        self.brake_to_turn(rel, speed, limit(a, most))
    }

    /// Hardest stop at a speed, m/s².
    fn stops(&self, speed: f64) -> f64 {
        // Whoever turns keeps the feet under them for the way back.
        let digs = if len(self.wish) < 0.02 { 0.95 } else { 0.18 };
        (self.habit.brake + digs * self.prep.braking - self.habit.fades * speed).max(2.)
    }
    /// Velocity with which somebody who stands brings the body over the feet.
    fn gather(&self) -> [f64; 2] {
        let (last, share) = match self.feet.map(|f| f.down) {
            [false, false] => return [0.; 2],
            [true, true] => (self.apart(), 1.),
            [first, _] => (Some(usize::from(first)), self.leads(usize::from(first))),
        };
        let [a, b] = match last {
            Some(last) => [flat(self.feet[1 - last].at), self.beside(last)],
            None => self.feet.map(|f| flat(f.at)),
        };
        let hip = flat(self.hip);
        let way = [0, 1].map(|k| share * (0.5 * (a[k] + b[k]) - hip[k]) / 0.25);
        limit(way, 0.3)
    }

    /// Forces of the air and of the water on somebody upright, and how deep they stand.
    pub(crate) fn around(&self) -> (Vec3, Vec3, f64) {
        self.forces(self.velocity)
    }
    /// Whether whoever gets up here stays up in the water, with a `share` of the limits in
    /// [`Self::legs`].
    pub(crate) fn finds_footing(&self, ground: &dyn Ground, ahead: f64, share: f64) -> bool {
        if self.wet.depth <= 0. {
            return true;
        }
        let (_, wade, wet) = self.forces_at(self.carried, self.wet.depth.min(1.78));
        let g = self.gravity;
        let all = self.mass() * g;
        let lifted = water::lift(self.build.mass, water::sunk(wet), g, &self.water_body);
        let weight = (all - lifted).max(0.15 * all);
        let push = norm(wade);
        let holds = match self.under_hips(ground, ahead).0 {
            Some(d) => self.decks[d].grip * weight,
            None => footing::grip(ground, self.hip[0], self.hip[2], weight, 0.),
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
    fn forces_at(&self, velocity: Vec3, deep: f64) -> (Vec3, Vec3, f64) {
        let w = level(flat(sub(self.wind, velocity)));
        let blow = scale(w, 0.5 * self.air * 0.60 * norm(w));
        if deep <= 0. {
            return (blow, [0.; 3], 0.);
        }
        let flow = sub(level(self.wet.flow), level(flat(velocity)));
        let wade = water::drag(water::front(deep), flow, &self.water_body);
        (scale(blow, 1. - deep / 1.78), wade, deep)
    }

    fn book(&mut self, i: usize, force: Vec3, ahead: f64, h: f64) {
        if force == [0.; 3] {
            return;
        }
        let back = scale(force, -h);
        self.books.feet = sub(self.books.feet, back);
        let heel = self.heel(self.feet[i].yaw);
        let f = &mut self.feet[i];
        if let Some((d, _)) = f.deck {
            let at = add(f.at, scale(f.forward(), -2. * heel * footing::HALVES));
            self.decks[d].push(at, back, self.origin, ahead);
        } else {
            f.heel += heel * f.load * h;
            f.given = add(f.given, back);
            f.pressed += f.load * h;
        }
    }

    /// Hand the loads of the tick to the ground.
    fn press(&mut self, ground: &mut dyn Ground, dt: f64) {
        crate::fall::press(&mut self.printed, ground, dt);
        for i in 0..2 {
            let f = &mut self.feet[i];
            let given = std::mem::take(&mut f.given);
            let pressed = std::mem::take(&mut f.pressed);
            let heel = std::mem::take(&mut f.heel);
            if pressed <= 0. {
                continue;
            }
            let forward = f.forward();
            let across = cross(f.normal, forward);
            // Heel and ball together: soft ground would keep a ridge between them.
            let heel = heel / pressed;
            for (toes, side) in [(false, -1.), (true, 1.)] {
                let share = 0.5 - side * heel;
                let (load, given) = (share * pressed / dt, scale(given, share));
                let contact = Contact {
                    wheel: Some(self.prints + 2 * i + usize::from(toes)),
                    point: add(f.at, scale(forward, side * footing::HALVES)),
                    normal: f.normal,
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
            let top = self.wet.top - 0.5 * self.wet.depth.min(1.);
            self.stir(ground, [self.hip[0], top, self.hip[2]], stirred);
        }
        for (at, push, size) in self.washed {
            if size > 0. {
                self.stir(ground, scale(at, 1. / size), push);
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
                // A rolling body can be at rest at its support while the hips move.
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

    /// Water moves with a stir, and gives back what it does not take.
    fn stir(&mut self, ground: &mut dyn Ground, at: Vec3, push: Vec3) {
        let rest = level(flat(sub(push, ground.stir(at, push))));
        self.velocity = add(self.velocity, scale(rest, 1. / self.mass()));
        self.books.water = add(self.books.water, rest);
    }

    /// When and where a boot goes through the surface, by the gap at both ends of its way.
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
        // A dry bed flush with the sole has zero gap but no water: clip to the wet side first.
        let (mut lo, mut hi) = (0., 1.);
        if before.depth <= 0. || after.depth <= 0. {
            let (mut dry, mut wet, mut shore) = if before.depth <= 0. {
                (0., 1., after)
            } else {
                (1., 0., before)
            };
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
        let Wet { top, depth, flow } = Wet {
            top: mix(before.top, after.top, part),
            depth: mix(before.depth, after.depth, part),
            flow: mixes(before.flow, after.flow, part),
        };
        let mut at = add(was, scale(delta, fraction));
        at[1] = top;
        let mut velocity = sub(scale(delta, 1. / h), level(flow));
        if hi > lo {
            // What is steeper than one in one is a front that they walk into.
            let wet = hi - lo;
            let run = wet * len(flat(delta));
            velocity[1] -= (after.top - before.top).clamp(-run, run) / (wet * h);
        }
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
        let flow = level(self.wet.flow);
        for (i, (was, _)) in was.into_iter().enumerate() {
            let f = &self.feet[i];
            let velocity = sub(scale(sub(f.at, was), 1. / h), flow);
            let speed = norm(velocity);
            let area = boot_area(velocity);
            let wet = ((self.wet.top - f.at[1]) / HIGH).clamp(0., 1.);
            let edge = Edge {
                at: sub(f.at, self.hip),
                velocity,
                long: level(heading(f.yaw)),
                shadow: area,
                opens: area,
                wet,
                drag: 0.5 * water::WATER * HOLDS * area * wet * speed * speed,
            };
            self.breaks[i + 2].go(&edge, self.hip, self.gravity, h);
        }
    }

    /// Air goes under behind what breaks the surface. The drag has paid for the splash.
    fn splash(&mut self, ground: &mut dyn Ground, dt: f64) {
        let prints = self.prints as u32;
        for (i, b) in self.breaks.into_iter().enumerate() {
            self.bubbles(ground, &b);
            if b.thrown <= 0. {
                continue;
            }
            let long = scale(b.from[1], 1. / b.thrown);
            let along = unit_or(level(flat(long)), X);
            for (left, sign) in [(0, -1.), (1, 1.)] {
                let out = scale(cross(Y, along), sign);
                let lip = LIPS | (prints << 3) | (2 * i as u32) | left;
                let gone = self.throw(ground, &b, [out, along], [0.5, 2., 0.], lip, dt);
                // The air has it now, until it lands.
                let gave = if self.floating {
                    &mut self.washed[i + 1].1
                } else {
                    &mut self.stirred
                };
                *gave = sub(*gave, gone);
            }
        }
        let body = self.body_entry;
        self.bubbles(ground, &body);
        if body.thrown > 0. {
            // A separate range from the two lips of each hand and foot.
            for (k, out) in [X, Z, scale(X, -1.), scale(Z, -1.)].into_iter().enumerate() {
                let lip = (2 * LIPS) | (prints << 2) | k as u32;
                let ways = [out, cross(Y, out)];
                let gone = self.throw(ground, &body, ways, [0.25, 0.5 * PI, 1e-9], lip, dt);
                self.stirred = sub(self.stirred, gone);
            }
        }
        self.plunges(ground);
    }
    fn bubbles(&self, ground: &mut dyn Ground, b: &Breaks) {
        if b.air > 0. {
            let [at, velocity] = b.left.map(|v| scale(v, 1. / b.air));
            // By assumption the water behind it goes half as fast.
            let velocity = add(level(self.wet.flow), scale(velocity, 0.5));
            ground.breathe(at, velocity, b.air, 0.);
        }
    }
    /// Throw a share of this water from an edge `along` the surface, so many widths long and over at
    /// least so much area. Returns the push of the jet.
    fn throw(
        &self,
        ground: &mut dyn Ground,
        b: &Breaks,
        [out, along]: [Vec3; 2],
        [share, widths, least]: [f64; 3],
        lip: u32,
        dt: f64,
    ) -> Vec3 {
        let mut at = scale(b.from[0], 1. / b.thrown);
        at[1] = self.wet.top;
        let (wide, up) = (b.wide / b.thrown, b.up / b.thrown);
        let (long, volume) = (widths * wide, share * b.thrown);
        let edge_velocity = level(self.wet.flow);
        let gone = ground.peel(&Jet {
            at: add(at, scale(out, wide)),
            edge: scale(along, long),
            edge_velocity,
            // Outwards as fast as up, by assumption.
            velocity: add(edge_velocity, scale(add(out, Y), up * FRAC_1_SQRT_2)),
            volume,
            thick: volume / (long * up * dt).max(least),
            from: add(at, scale(out, 0.5 * wide)),
            across: scale(out, wide),
            dt,
            seed: self.ticks.wrapping_mul(0x9e37_79b9) ^ lip,
            lip,
            step: self.ticks,
            ..Jet::default()
        });
        level(flat(gone))
    }
    /// Foam and waves of a body that falls into the water.
    fn plunges(&self, ground: &mut dyn Ground) {
        const HALF: i128 = 3;
        const SIDE: usize = (2 * HALF + 1) as usize;
        let [impulse, energy, area] = self.plunge;
        if impulse <= 0. || self.wet.depth <= 0.05 {
            return;
        }
        let radius = (area / PI).sqrt().clamp(0.25, 0.75);
        let [x, _, z] = self.hip;
        if energy > 0. {
            let at = [x, self.wet.top, z];
            let deep = radius.min(self.wet.depth.max(0.1));
            let foam = foam::broken_under(energy, deep, self.gravity);
            ground.froth(at, at, radius, foam);
        }
        let Some(waves) = ground.waves() else { return };
        let cell = swell::CELLS[0];
        let loc = self.origin.translated([x, 0., z]);
        let [(cx, fx), (cz, fz)] = swell::cell(loc);
        let sigma = (0.5 * radius).max(cell);
        let weights: [f64; SIDE * SIDE] = std::array::from_fn(|k| {
            let off = |k: usize, f: f64| (k as f64 - HALF as f64 + 0.5 - f) * cell;
            let (rx, rz) = (off(k % SIDE, fx), off(k / SIDE, fz));
            (-(rx * rx + rz * rz) / (2. * sigma * sigma)).exp()
        });
        let sum: f64 = weights.iter().sum();
        // An impulse shifts the potential by -J / (rho * cell^2) (Kranzer and Keller 1959).
        let factor = -impulse / (water::WATER * cell * cell * sum);
        waves.give(&swell::Gift {
            chart: loc.chart,
            corner: [cx - HALF, cz - HALF],
            size: [SIDE; 2],
            cells: &weights.map(|w| [0., (w * factor) as f32]),
        });
    }

    /// Breath, and what the ground and the water took per metre.
    fn tire(&mut self, speed: f64, dt: f64) {
        if self.gone > 1. {
            self.books.ground += self.crushed;
            let step = std::mem::take(&mut self.crushed) / std::mem::take(&mut self.gone);
            let chose = len(self.wish);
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
        // The reference paces are outdoors: charge only what a headwind adds to still air.
        let v = self.moves();
        let over_ground = len(v);
        let wind = -dot2(flat(blow), v) / over_ground.max(0.1);
        let extra = (wind - 0.5 * self.air * 0.60 * over_ground.powi(2)).max(0.);
        let along = extra - dot2(flat(wade), v) / over_ground.max(0.1);
        self.wading += (along.max(0.) - self.wading) * nears(dt, 0.5);
        // Each step takes as much on the way to that pace and on the way to a stop.
        let step = self.way.drag * self.covers(len(self.wish));
        let way = Way {
            drag: step / self.covers(speed) + self.wading / self.build.mass,
            ..self.way
        };
        let work = std::mem::take(&mut self.muscle_work);
        let power = if self.lies() || work > 0. {
            self.effort.standing + work / (self.build.mass * dt * effort::MUSCLE)
        } else if self.floating {
            let [x, z] = [0, 1].map(|k| self.velocity[2 * k] - self.wet.flow[k]);
            effort::swimming(x.hypot(z), self.swim.flat, &self.effort)
        } else if self.run {
            effort::running(speed, way, &self.effort)
        } else {
            effort::walking(speed, way, &self.effort)
        };
        self.books.burned += power * self.build.mass * dt;
        self.wind_left.spend(power, dt, &self.effort);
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
        let v = self.moves();
        let fast = len(v);
        // The head of a swimmer comes first, and nobody steps up there.
        let (base, reach) = match self.floating {
            true => (self.hip[1] - 0.5, 0.26 + 0.6 * self.swim.tilt.sin().max(0.)),
            false => (
                self.hip[1] - if self.fall.is_some() { 0.1 } else { STAND },
                0.26,
            ),
        };
        if fast > 1e-3 {
            let [x, z] = along(flat(self.hip), v.map(|v| v / fast), reach);
            let top = ground.height(x, z);
            if top > base + 0.75 {
                // Out along the way down, sideways motion stays.
                let slope = flat(ground.sample(x, z).normal);
                let steep = len(slope);
                if steep > 0.05 {
                    let n = level(slope.map(|v| v / steep));
                    let into = -dot2(v, flat(n));
                    if into > 0. {
                        let j = scale(n, into * self.mass());
                        self.velocity = add(self.velocity, scale(j, 1. / self.mass()));
                        self.hip = add(self.hip, scale(n, into * h));
                        self.books.feet = add(self.books.feet, j);
                        self.lay([x, base + 0.8, z], n, scale(j, -1.));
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
            let moves = self.decks[i].velocity_at(low, self.origin, ahead);
            let into = -dot(sub(self.velocity, moves), n);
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
