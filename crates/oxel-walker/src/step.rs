//! One tick on foot. Everything that moves the body is a force from the ground,
//! a deck, water, air or weight, and the other side gets the same back.
use crate::{
    effort::{self, Way},
    footing::{self, Bed, SOLE},
    gait::{Gait, walk_to_run},
    person::*,
    swim::{Breaks, Swim},
    water,
};
use oxel_ground::{Contact, Ground, Jet, Location, Underside};
use oxel_systems::{GRAVITY, math::*};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::LazyLock;

/// The highest step taken without hands, m.
const STEP_UP: f64 = 0.5;
/// How low the hips go when the legs stop a fall, over the soles, m.
const SQUAT: f64 = 0.42;
/// How far the weight can be brought back under the feet, m, and beyond which
/// distance nobody catches themselves any more.
const CATCH: f64 = 0.28;
const LOST: f64 = 0.45;
/// Speed below which somebody who wants to go nowhere stands, m/s.
const STANDS: f64 = 0.45;
/// How far a foot of somebody who stands may be from its place beside the other, m,
/// and between two feet side by side.
const APART: f64 = 0.07;
const BESIDE: f64 = 2.5 * HALF;
/// Room that a push along the ground leaves below what the feet held of late.
const MARGIN: f64 = 0.93;
/// Hardest stop, m/s², and how much of it is lost for each m/s (J Hum Kinet
/// 2025, PMC11812162: on average 4.7 from 5.3 m/s and 4.2 from 7.7 m/s).
const BRAKE: [f64; 2] = [6.6, 0.44];
/// The number of the first sheet of water that people throw. Tyres and hulls have
/// lower ones.
const LIPS: u32 = 1 << 24;
/// Half the thickness of somebody who lies, m.
const FLAT: f64 = 0.16;
/// Area of somebody who lies, seen from above, m²: 1.78 m by the breadth of a body
/// with its arms, 0.4 m.
const LYING: f64 = 0.7;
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
        self.ease(dt);
        if !std::mem::replace(&mut self.placed, true) {
            let floor = self
                .under(ground, self.hip[0], self.hip[1] + 2., self.hip[2], 0.)
                .1
                .floor();
            self.hip[1] = floor + STAND;
            self.level = floor;
            self.plant();
            self.settle(ground, 0.);
        }
        self.notice(ground, dt);
        if self.rests(ground) {
            self.tire(0., dt);
            return;
        }
        let steps = (dt * 240.).ceil().max(1.) as usize;
        let h = dt / steps as f64;
        let from = self.hip;
        self.span = dt;
        self.washed = Default::default();
        self.breaks = self.breaks.map(Breaks::next);
        self.ticks = self.ticks.wrapping_add(1);
        for k in 0..steps {
            let ahead = k as f64 * h;
            if self.fall.is_some() {
                self.tumble(ground, ahead, h);
            } else if self.floating {
                self.swim(ground, ahead, h);
            } else {
                self.legs(ground, ahead, h);
            }
            let swims = f64::from(u8::from(self.swims()));
            self.afloat += (swims - self.afloat) * (h / 0.2).min(1.);
        }
        let moved = sub(self.hip, from);
        self.tire((moved[0].hypot(moved[2]) / dt).min(10.), dt);
        self.press(ground, dt);
    }

    /// Go over into standing and out of it, never at once.
    fn ease(&mut self, dt: f64) {
        let halts = self.intent.go == [0.; 2] && !self.floating;
        let slow = norm(sub(self.velocity, self.carried)) < STANDS;
        let stands =
            halts && slow && self.grounded() && self.fall.is_none() && self.spring.is_none();
        self.halts = (self.halts + if halts { dt / 0.12 } else { -dt / 0.12 }).clamp(0., 1.);
        self.rest = (self.rest + if stands { dt / 2. } else { -dt / 0.4 }).clamp(0., 1.);
        self.idle += dt;
    }

    fn rebase(&mut self, origin: Location) {
        let by = self.origin.relative_to(origin);
        if self.origin != origin {
            self.hip = add(self.hip, by);
            self.level += by[1];
            self.kept = self.kept.map(|y| y + by[1]);
            for f in &mut self.feet {
                f.at = add(f.at, by);
                f.from = add(f.from, by);
            }
            self.origin = origin;
        }
    }

    /// The highest thing at or below `y` that a sole can stand on, and the deck
    /// that it belongs to.
    fn under(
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
    fn settle(&mut self, ground: &dyn Ground, ahead: f64) {
        for i in 0..2 {
            let at = self.feet[i].at;
            let (deck, bed) = self.under(ground, at[0], at[1] + STEP_UP, at[2], ahead);
            let f = &mut self.feet[i];
            (f.bed, f.seen) = (bed, bed.top);
            f.sink = bed.depth(0.25 * (self.build.mass + self.build.load) * self.gravity);
            f.at[1] = bed.top - f.sink;
            f.normal = bed.normal;
            f.deck = deck.map(|d| (d, self.decks[d].local(f.at, self.origin, ahead)));
        }
    }

    /// Look at the water, the way ahead and what the player wants.
    fn notice(&mut self, ground: &dyn Ground, dt: f64) {
        let [x, _, z] = self.hip;
        let s = ground.sample(x, z);
        self.wet = if s.water_depth > 0. {
            // Waves that come through lift and carry whoever is in the water.
            let wave = ground.wave(x, z);
            let depth = (s.water_depth + wave.height).max(0.);
            Wet {
                top: s.height + depth,
                depth,
                flow: [0, 1].map(|k| s.water_velocity[k] + wave.velocity[2 * k]),
            }
        } else {
            Wet {
                top: s.height,
                depth: 0.,
                flow: [0.; 2],
            }
        };
        self.way.rough = if s.snow_depth > 0.004 { 0.3 } else { 0. };
        let on_deck = self.feet.iter().any(|f| f.down && f.deck.is_some());
        // Who wants to go somewhere swims once the water is at their chest, where
        // legs hardly hold them any more. Who stands waits until it is at the neck.
        // Nobody has measured where people change over.
        let was = self.floating;
        let deep = match (was, self.intent.go != [0.; 2]) {
            (false, true) => 1.10,
            (true, true) => 0.95,
            (false, false) => 1.32,
            (true, false) => 1.22,
        };
        // Somebody who lies in the water has the hips at its surface.
        let sunk = self.wet.top - self.hip[1]
            > if was || self.fall.is_some() {
                -0.4
            } else {
                deep - 0.1 - STAND
            };
        self.floating = s.water_depth > deep && !on_deck && sunk;
        if self.fall.is_none() {
            if self.floating && !was {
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
            self.wish = [0.; 2];
            self.way = Way {
                grade: 0.,
                load: self.build.load / self.build.mass,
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
        let grade = (height(0.75) - height(-0.35)) / 1.1;
        self.way.grade += (grade - self.way.grade) * -(-dt / 0.35).exp_m1();
        self.way.load = self.build.load / self.build.mass;
        self.way.weight = weight;
        // Walking backwards or sideways is slower.
        let along = dir[0] * facing.sin() + dir[1] * facing.cos();
        let turned = 0.8 + 0.2 * along.max(-1.);
        let fast = self.build.pace[1] * weight.powf(0.25).min(1.);
        let speed = if self.intent.crouch {
            effort::stroll(0.8 * want, self.way)
        } else if self.intent.run {
            self.wind_left.run(
                (fast * want * if along < 0.5 { 0.5 } else { 1. }).max(0.5),
                self.way,
            )
        } else {
            // Short steps push less along the ground. People take them where
            // it is slippery, unless they are in a hurry: 0.46 m at 0.65 m/s
            // with a friction of 0.12 (Hsu et al. 2016). Steps grow with the
            // friction, and the pace with their square.
            let careful = 0.36 + 21. * self.hold * self.hold;
            effort::stroll((self.build.pace[0] * want).min(careful), self.way)
        };
        // Nobody wades faster than they can lean against the water. What flows along with
        // them does not count: they stir that themselves.
        let against = (dir[0] * self.wet.flow[0] + dir[1] * self.wet.flow[1]).min(0.);
        let wades =
            water::wade(self.build.mass, self.mass(), self.wet.depth, self.gravity) + against;
        self.wish = dir.map(|d| d * (speed * turned).min(wades.max(0.2)));
    }

    /// Standing still costs nothing once the ground has settled under the feet.
    fn rests(&mut self, ground: &dyn Ground) -> bool {
        self.still > 0.5
            && self.wet.depth < 0.05
            && norm(self.wind) < 8.
            && self.feet.iter().all(|f| {
                f.deck.is_none() && (ground.height(f.at[0], f.at[2]) - f.seen).abs() < 0.004
            })
    }

    fn legs(&mut self, ground: &mut dyn Ground, ahead: f64, h: f64) {
        let (g, m) = (self.gravity, self.mass());
        let weight = g / GRAVITY;
        self.stand_on_decks(ahead);
        let carrier = self.carrier(ahead);
        let rel = [self.velocity[0] - carrier[0], self.velocity[2] - carrier[2]];
        let speed = rel[0].hypot(rel[1]);
        let want = self.wish[0].hypot(self.wish[1]);
        let quick = speed.max(want);
        self.run =
            quick > walk_to_run(weight) * if self.run { 0.9 } else { 1.05 } && !self.intent.crouch;
        let gait = if self.run {
            Gait::run(speed.max(want.min(2.)), weight, self.intent.run)
        } else {
            Gait::walk(
                (0.5 * (speed + want)).max(if want > 0.02 { 0.25 } else { 0.9 }),
                weight,
            )
        };
        self.stay = gait.contact;
        self.turn(speed, h);

        for f in &mut self.feet {
            f.time += h;
        }
        self.jump(h);
        let walks = want > 0.02 || speed > STANDS;
        self.lift(gait, walks);
        self.swing(ground, gait, rel, ahead, h);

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
                let want = limit(free, MARGIN * self.hold * load);
                // What wind and water push with and the feet cannot hold.
                let beyond = (pushed / g.max(0.1) - MARGIN * self.hold).max(0.) * load / m;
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
                for k in 0..2 {
                    short[k] += trips * (want[k] - push[i][2 * k]) / m + lost[k];
                }
                // A sole that does not hold runs away from the body.
                let mut slide = [0.; 3];
                if slips {
                    let v = [rel[0] - self.wish[0], 0., rel[1] - self.wish[1]];
                    let v = sub(v, scale(f.normal, dot(v, f.normal)));
                    if dot(v, held) < 0. {
                        slide = v;
                    }
                }
                let f = &mut self.feet[i];
                (f.load, f.push) = (n, push[i]);
                f.slip = add(f.slip, scale(sub(slide, f.slip), (h / 0.02).min(1.)));
                let step = scale(f.slip, h);
                f.at = add(f.at, step);
                f.slid += norm(step);
            }
            // They remember the steps that bore their weight.
            self.hold += (hold - self.hold * bore) / (m * g.max(0.1)) * (h / 0.3).min(1.);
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
            water::lift(self.build.mass, water::sunk(wet), g)
        } else {
            0.
        };
        let feet = add(push[0], push[1]);
        let total = [
            feet[0] + blow[0] + wade[0],
            feet[1] + lifted - m * g,
            feet[2] + blow[2] + wade[2],
        ];
        self.velocity = add(self.velocity, scale(total, h / m));
        self.hip = add(self.hip, scale(self.velocity, h));
        for (i, &force) in push.iter().enumerate() {
            self.book(i, force, ahead, h);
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
        for k in 0..2 {
            let turn = 1.3 * blow[2 * k] + 0.5 * wet * wade[2 * k];
            let lean = if grounded {
                turn / (m * g - lifted).max(0.15 * m * g) + swept[k]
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
            CATCH,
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
        let off = self.sway[0].hypot(self.sway[1]);
        // The legs gave way.
        let deep =
            self.hip[1] < ground.height(self.hip[0], self.hip[2]) + 0.28 && self.velocity[1] < 0.;
        if off > LOST || deep {
            let way = if off > 0.05 {
                self.sway.map(|s| s / off)
            } else {
                crate::person::heading(self.yaw)
            };
            self.topple(way);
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

    pub(crate) fn turn(&mut self, speed: f64, h: f64) {
        // Legs only run ahead. A runner who wants to go elsewhere leans into a bend
        // and the body follows the way, unless the player holds the view.
        let v = sub(self.velocity, self.carried);
        let way = v[0].atan2(v[2]);
        let free = PI - (PI - 0.5) * smooth((v[0].hypot(v[2]) - 2.) / 1.5);
        let aim = match self.intent.face {
            None if !self.floating => way + between(way, self.aim).clamp(-free, free),
            _ => self.aim,
        };
        let off = between(self.yaw, aim);
        // Nobody turns a run on the spot.
        let rate = 9. / (1. + 0.35 * speed);
        self.yaw += (off * (10. * h).min(1.)).clamp(-rate * h, rate * h);
        self.yaw = between(0., self.yaw);
    }

    fn jump(&mut self, h: f64) {
        let pressed = self.intent.jump && !self.jumped;
        self.jumped = self.intent.jump;
        if pressed && self.spring.is_none() && self.grounded() && !self.hard {
            let running = self.velocity[0].hypot(self.velocity[2]) > 1.8;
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
                let force = 0.876 * self.build.legs / self.mass();
                let slows = 0.22 * stroke * force;
                s.speed =
                    (slows * slows + 2. * stroke * (force - self.gravity).max(1.)).sqrt() - slows;
                s.push = 2. * stroke / s.speed;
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
            trail: [f.at[0] - self.hip[0], f.at[2] - self.hip[2]],
            from_yaw: f.yaw,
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
        if self.spring.is_some() || self.hard {
            return;
        }
        let far = |f: &Foot| (f.at[0] - self.hip[0]).hypot(f.at[2] - self.hip[2]);
        let away = self.feet.map(|f| far(&f));
        // Stretched to the tip of the toes.
        let long = [0, 1].map(|i| self.hip[1] - self.feet[i].at[1] > reach_back(away[i]) + 0.004);
        let [a, b] = self.feet.map(|f| f.down);
        if self.run {
            if a && b {
                // The first push of a run comes from the leg in front.
                let first = self.behind();
                self.leave(first);
                self.feet[1 - first].time = self.feet[1 - first].time.min(0.3 * gait.contact);
                return;
            }
            for i in 0..2 {
                if self.feet[i].down
                    && (self.feet[i].time >= gait.contact || away[i] > 0.75 || long[i])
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
            if (since < gait.contact - gait.step || sinks) && away[older] < 0.68 && !long[older] {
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
    /// The foot that has yet to close the stride of somebody who stands: the one
    /// farther from the body. Once both are side by side that is all, unless something
    /// pushes the body off its feet.
    fn apart(&self) -> Option<usize> {
        let away = self
            .feet
            .map(|f| (f.at[0] - self.hip[0]).hypot(f.at[2] - self.hip[2]));
        let last = usize::from(away[1] > away[0]);
        let (f, to) = (&self.feet[last], self.beside(last));
        let turned = 0.25 * (between(f.yaw, self.yaw).abs() - 0.6).max(0.);
        let gap = (f.at[0] - to[0]).hypot(f.at[2] - to[1]) + turned;
        (gap > APART || away[last] > 0.3).then_some(last)
    }
    /// The place of a foot next to the other one.
    fn beside(&self, i: usize) -> [f64; 2] {
        let (other, out) = (self.feet[1 - i].at, side(self.yaw, i));
        [other[0] + BESIDE * out[0], other[2] + BESIDE * out[1]]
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
        let [x, z] = self.wish;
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
            let whole = (2. * gait.step - gait.contact).max(0.16);
            // Late or falling over: hurry.
            let hurry = 1. + 3. * (self.sway[0].hypot(self.sway[1]) / LOST).min(1.);
            f.time += h * (hurry - 1.);
            let s = (f.time / whole).min(1.);
            let left = if airborne && self.velocity[1] < 0. {
                0.03
            } else {
                whole * (1. - s)
            };

            // Land so that the body passes over the foot in the middle of its
            // time on the ground, further out to brake and further back to push.
            let mut out = side(self.yaw, i).map(|v| v * if self.run { 0.5 * HALF } else { HALF });
            // The heel leaves late, so that more of that time is behind the hips.
            let share = if self.run { 0.45 } else { 0.41 };
            let mut half = if speed > 0.1 || want > 0.02 {
                share * gait.contact
            } else {
                0.
            };
            if !self.run {
                // The last step is as long as the body takes to stop over it.
                half += (half.min(0.5 * speed / self.stops(speed)) - half) * self.halts;
            }
            let mut to = [0, 1].map(|k| {
                let v = rel[k] + self.carried[2 * k];
                let brake = (0.06 * (rel[k] - self.wish[k])).clamp(-0.15, 0.15);
                v * left + rel[k] * half + brake + 0.6 * self.sway[k]
            });
            if speed < 0.1 && want < 0.02 {
                out = out.map(|v| v * 1.25);
            }
            // Feet do not cross when somebody goes sideways.
            let across = to[0] * out[0] + to[1] * out[1];
            if across < 0. {
                let unit = side(self.yaw, i);
                let c = 0.75 * (to[0] * unit[0] + to[1] * unit[1]);
                to = [to[0] - c * unit[0], to[1] - c * unit[1]];
            }
            let to = limit(to, 0.72 + 0.2 * f64::from(u8::from(self.run)));
            let mut aim = [self.hip[0] + to[0] + out[0], self.hip[2] + to[1] + out[1]];
            // Who stops closes the stride: next to the foot that carries the body, as
            // long as it does and the body has not left it behind.
            let next = self.feet[1 - i];
            if next.down {
                let off = (next.at[0] - self.hip[0]).hypot(next.at[2] - self.hip[2]);
                let closes = self.halts
                    * self.leads(i)
                    * (1. - speed / STANDS).clamp(0., 1.)
                    * ((0.4 - off) / 0.1).clamp(0., 1.);
                let beside = self.beside(i);
                aim = [0, 1].map(|k| aim[k] + (beside[k] - aim[k]) * closes);
            }
            let base = self.level;
            let find = |[x, z]: [f64; 2]| self.under(ground, x, base + STEP_UP + 0.35, z, ahead);
            let mut spot = find(aim);
            // Too high to step on: come closer.
            for share in [0.6, 0.25] {
                if spot.1.floor() <= base + STEP_UP {
                    break;
                }
                aim = [
                    self.hip[0] + share * to[0] + out[0],
                    self.hip[2] + share * to[1] + out[1],
                ];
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
                    if other.1.floor() <= base + STEP_UP && good(&other.1, off) > good(&spot.1, 0.)
                    {
                        spot = other;
                        aim = next;
                    }
                }
            }
            // Out of reach: put it down closer, where the leg is long enough.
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
                && tall > reach(0.45 * gait.contact * speed) - 0.08;
            if (airborne || s > 0.9) && far > near && !early {
                aim = [0, 1].map(|k| self.hip[2 * k] + to[k] * near / far + out[k]);
                spot = find(aim);
            }
            let (deck, bed) = spot;
            let floor = bed.top;
            let aside = (aim[0] - self.hip[0]).hypot(aim[1] - self.hip[2]);
            let hang = self.hip[1] - reach(aside);

            // Up first and then forward, by as much as the foot is stuck.
            let slow = (f.sink / 0.3).min(1.);
            let e = smooth(((s - 0.25 * slow) / (1. - 0.25 * slow)).max(0.));
            let clear = 0.04 + 0.9 * f.sink + if self.run { 0.10 } else { 0. };
            // It leaves the ground at rest and then goes along with the body.
            let along = smooth(s / 0.4);
            for k in 0..2 {
                let from = f.from[2 * k];
                let start = from + (self.hip[2 * k] + f.trail[k] - from) * along;
                f.at[2 * k] = start + (aim[k] - start) * e;
            }
            let goal = floor.max(hang);
            f.at[1] = f.from[1]
                + (goal - f.from[1]) * smooth(s * 1.15)
                + clear * (PI * s).sin().max(0.).powf(0.8);
            if s >= 1. {
                f.at[1] = goal;
            }
            f.yaw = f.from_yaw + between(f.from_yaw, self.yaw) * e;
            // The hips go on until it lands.
            let then =
                [0, 1].map(|k| aim[k] - self.hip[2 * k] - (rel[k] + self.carried[2 * k]) * left);
            (f.part, f.meets) = (s, bed.floor() + reach(then[0].hypot(then[1])));
            f.normal = Y;
            // Toes hang down behind the body and come up in front of it.
            let brisk = (speed / 1.2).min(1.);
            let last = if self.run { 0.02 } else { -0.30 * brisk };
            let next = 0.75 * brisk * (1. - smooth(1.6 * s)) + last * smooth(2. * s - 1.);
            f.pitch += (next - f.pitch) * (h / 0.04).min(1.);
            let drops = self.velocity[1] - self.carried[1] < 0.15;
            let lands = if self.run || airborne {
                s > 0.45 && drops
            } else {
                s >= 1.
            };
            if lands && !early && floor >= hang - 0.008 {
                f.at = [aim[0], floor, aim[1]];
                f.down = true;
                f.time = 0.;
                (f.sink, f.slid, f.slip, f.load) = (0., 0., [0.; 3], 0.);
                f.asks = 0.;
                (f.bed, f.seen) = (bed, bed.top);
                f.normal = bed.normal;
                f.deck = deck.map(|d| (d, self.decks[d].local(f.at, self.origin, ahead)));
                if airborne {
                    self.level = bed.floor().min(self.hip[1] - SQUAT);
                    self.hard |= self.velocity[1] - self.carried[1] < -1.7;
                }
                self.books.steps += 1;
                self.phase = 0.5 * i as f64;
                self.strides += 1;
            }
            self.feet[i] = f;
        }
        self.phase =
            (self.phase + h / (2. * gait.step) * smooth(3. * speed.max(want))).rem_euclid(1.);

        // Loaded soles go down as far as the ground lets them.
        for i in 0..2 {
            let f = self.feet[i];
            if f.down {
                let part = (f.time / gait.contact - 0.6) / 0.4;
                let next = if want > 0.02 || speed > 0.3 {
                    0.6 * (speed / 1.2).min(1.) * smooth(part)
                } else {
                    0.
                };
                self.feet[i].pitch += (next - f.pitch) * (h / 0.03).min(1.);
            }
            let f = self.feet[i];
            if !f.down || f.deck.is_some() {
                continue;
            }
            let f = &mut self.feet[i];
            // Somebody who stands does so on the whole sole.
            let part = if want > 0.02 || speed > 0.1 { 1. } else { 0.5 };
            let more = (f.bed.depth(part * f.asks) - f.sink).clamp(0., 1.2 * h);
            f.sink += more;
            self.crushed += more * f.load;
            let slides = norm(f.slip) > 0.05;
            let y = f.bed.top - f.sink;
            f.at[1] = if slides { y } else { y.min(f.at[1]) };
            f.normal = f.bed.normal;
        }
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
        self.level += (floor - self.level).clamp(-pace.max(2. * h), pace);
        let rate = (self.level - before) / h;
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
        let crouch = if self.intent.crouch { 0.34 } else { 0. };
        if self.run && !self.hard && self.spring.is_none() {
            let f = self
                .feet
                .iter()
                .find(|f| f.down)
                .expect("a foot is on the ground");
            // Come back up to the usual height if the last steps were low.
            let part = (PI * f.time / gait.contact).sin();
            let low = (floor + reach(0.45 * gait.contact * speed) - 0.05 * part - self.hip[1])
                .clamp(-0.1, 0.2);
            let air = (gait.step - gait.contact).max(0.08);
            return kick(f.time, gait.contact, gait.leap(g) + low / air).clamp(0., strong * 1.3);
        }
        let dip = if self.spring.is_some() { 0.24 } else { 0. };
        // Between two steps the hips rise by 2.7 cm at 0.7 m/s and by 4.8 cm at
        // 1.6 m/s (Orendurff et al. 2004), and are lowest while both feet are
        // down.
        let rise = (0.004 + 0.0325 * speed) * smooth(speed / 0.4) * (1. - 2. * crouch);
        let low = STAND.min(reach(0.41 * gait.contact * speed) + rise) - rise;
        let since = self
            .feet
            .iter()
            .filter(|f| f.down)
            .map(|f| f.time)
            .fold(f64::MAX, f64::min);
        let part = (since - 0.5 * (gait.contact - gait.step)) / gait.step;
        let (sin, cos) = (TAU * part.min(1.)).sin_cos();
        let quick = if part < 1. { TAU / gait.step } else { 0. };
        let usual = self.level + low + 0.5 * rise * (1. - cos) - crouch - dip;
        let mut to = usual;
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
            to = to.min(f.at[1] + if front { reach(far) } else { reach_back(far) } + 0.01);
        }
        let wave = if to < usual {
            [0.; 2]
        } else {
            [0.5 * rise * quick * sin, 0.5 * rise * quick * quick * cos]
        };
        let mut a = wave[1] + 200. * (to - self.hip[1]) + 24. * (rate + wave[0] - v);
        // Nobody drops onto the next step.
        a = a.max(-0.45 * g);
        // Stop a fall within what is left of the legs.
        let room = (self.hip[1] - self.level - SQUAT).max(0.04);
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
        let stands = self.wish[0].hypot(self.wish[1]) < 0.02 && speed < STANDS;
        let soon = if stands { 0.08 } else { 0.12 };
        let wish = if stands { self.gather() } else { self.wish };
        let mut a = [0, 1].map(|k| (wish[k] - self.drift[k] - rel[k]) / soon);
        // Hold against wind and water, which the legs feel.
        let (blow, wade, _) = self.around();
        a[0] -= (blow[0] + wade[0]) / self.mass();
        a[1] -= (blow[2] + wade[2]) / self.mass();
        let [most, top] = self.build.drive;
        if speed > 0.1 {
            let dir = [rel[0] / speed, rel[1] / speed];
            let along = a[0] * dir[0] + a[1] * dir[1];
            let room = most * (1. - speed / top).max(0.);
            if along > room {
                a = [0, 1].map(|k| a[k] + (room - along) * dir[k]);
            }
            let brake = self.stops(speed);
            if along < -brake {
                a = [0, 1].map(|k| a[k] - (brake + along) * dir[k]);
            }
        }
        limit(a, most)
    }

    /// Hardest stop at a speed, m/s².
    fn stops(&self, speed: f64) -> f64 {
        (BRAKE[0] - BRAKE[1] * speed).max(2.)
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
    fn around(&self) -> (Vec3, Vec3, f64) {
        self.forces(self.velocity)
    }
    /// The same for somebody who moves with `velocity`.
    fn forces(&self, velocity: Vec3) -> (Vec3, Vec3, f64) {
        let w = sub(self.wind, velocity);
        let w = [w[0], 0., w[2]];
        let blow = scale(w, 0.5 * self.air * 0.60 * norm(w));
        let level = if self.wet.depth > 0. {
            (self.wet.top - self.hip[1] + STAND).clamp(0., 1.78)
        } else {
            0.
        };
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
            water::drag(water::front(level), q),
            level,
        )
    }

    fn book(&mut self, i: usize, force: Vec3, ahead: f64, h: f64) {
        if force == [0.; 3] {
            return;
        }
        let back = scale(force, -h);
        self.books.feet = sub(self.books.feet, back);
        let f = &mut self.feet[i];
        match f.deck {
            Some((d, _)) => self.decks[d].push(f.at, back, self.origin, ahead),
            None => {
                f.given = add(f.given, back);
                f.pressed += f.load * h;
            }
        }
    }

    /// Hand the loads of the tick to the ground.
    fn press(&mut self, ground: &mut dyn Ground, dt: f64) {
        let walks = self.wish != [0.; 2] || self.velocity[0].hypot(self.velocity[2]) > 0.1;
        for i in 0..2 {
            let f = &mut self.feet[i];
            let (given, pressed) = (std::mem::take(&mut f.given), std::mem::take(&mut f.pressed));
            if pressed <= 0. {
                continue;
            }
            let [x, z] = heading(f.yaw);
            let n = f.normal;
            let forward = unit_or(sub([x, 0., z], scale(n, x * n[0] + z * n[2])), [x, 0., z]);
            let across = cross(n, forward);
            // The weight goes from the heel to the ball in the first half second.
            let ball = if walks {
                smooth((f.time / self.stay - 0.15) / 0.4)
            } else {
                0.5
            };
            let ball = if (0.02..0.98).contains(&ball) {
                ball
            } else {
                ball.round()
            };
            for (toes, share) in [(false, 1. - ball), (true, ball)] {
                let load = share * pressed / dt;
                if share == 0. {
                    continue;
                }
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
                    impulse: scale(given, share),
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
        let stirred = std::mem::take(&mut self.stirred);
        if stirred != [0.; 3] {
            let level = self.wet.top - 0.5 * self.wet.depth.min(1.);
            let took = ground.stir([self.hip[0], level, self.hip[2]], stirred);
            let rest = sub([stirred[0], 0., stirred[2]], [took[0], 0., took[2]]);
            self.velocity = add(self.velocity, scale(rest, 1. / self.mass()));
            self.books.water = add(self.books.water, rest);
        }
        self.splash(ground, dt);
        for (at, push, size) in self.washed {
            if size > 0. {
                let took = ground.stir(scale(at, 1. / size), push);
                let rest = sub([push[0], 0., push[2]], [took[0], 0., took[2]]);
                self.velocity = add(self.velocity, scale(rest, 1. / self.mass()));
                self.books.water = add(self.books.water, rest);
            }
        }
        for (at, normal, force) in std::mem::take(&mut self.laid) {
            let load = dot(force, normal).abs() / dt;
            let contact = Contact {
                point: at,
                normal,
                forward: [normal[1], -normal[0], 0.],
                impulse: force,
                normal_load: load,
                pressure: load / (BACK[0] * BACK[1]),
                length: BACK[0],
                width: BACK[1],
                dt,
                ..Contact::default()
            };
            // Whoever leans on a wall touches it with their side.
            if normal[1] > 0.5 {
                ground.apply_shape(contact, &BACK_SIDE);
            } else {
                ground.apply(contact);
            }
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
                self.washed[i + 1].1 = sub(self.washed[i + 1].1, [gone[0], 0., gone[2]]);
            }
        }
    }

    /// Breath, and what the ground and the water took per metre.
    fn tire(&mut self, speed: f64, dt: f64) {
        self.gone += speed * dt;
        if self.gone > 0.8 {
            let drag = std::mem::take(&mut self.crushed) / (self.gone * self.build.mass);
            self.books.ground += drag * self.gone * self.build.mass;
            self.way.drag += (drag + self.wading / self.build.mass - self.way.drag) * 0.4;
            self.gone = 0.;
        } else if speed < 0.05 {
            self.crushed = 0.;
        }
        let (blow, wade, _) = self.around();
        let hinder = add(blow, wade);
        let along = -(hinder[0] * self.velocity[0] + hinder[2] * self.velocity[2])
            / norm(self.velocity).max(0.1);
        self.wading += (along.max(0.) - self.wading) * -(-dt / 0.5).exp_m1();
        let power = if self.floating {
            let [x, z] = [0, 1].map(|k| self.velocity[2 * k] - self.wet.flow[k]);
            effort::swimming(x.hypot(z), self.swim.flat)
        } else if self.run {
            effort::running(speed, self.way)
        } else {
            effort::walking(speed, self.way)
        };
        self.books.burned += power * self.build.mass * dt;
        self.wind_left.spend(power, dt);
    }

    /// Start to fall over to one side.
    pub(crate) fn topple(&mut self, way: [f64; 2]) {
        if self.fall.is_none() {
            self.books.falls += 1;
            let from = (self.hip[1] - self.level).clamp(FLAT, STAND);
            self.fall = Some(Fall {
                way,
                from,
                tilt: 0.15,
                rate: 1.2,
                time: 0.,
                rise: None,
            });
            self.sway = [0.; 2];
            self.spring = None;
            self.hard = false;
            for i in 0..2 {
                self.leave(i);
            }
        }
    }

    /// Falling, lying and getting up. The body meets the ground with its side.
    fn tumble(&mut self, ground: &mut dyn Ground, ahead: f64, h: f64) {
        let Some(mut fall) = self.fall else { return };
        let (g, m) = (self.gravity, self.mass());
        fall.time += h;
        let [x, _, z] = self.hip;
        let (deck, spot) = self.under(ground, x, self.hip[1] + 0.3, z, ahead);
        fall.rate += (g / 0.9 * (0.5 * PI * fall.tilt).sin() - 1.5 * fall.rate) * h;
        fall.tilt = (fall.tilt + fall.rate * h).min(1.);
        let mut tall = FLAT + (fall.from - FLAT) * (0.5 * PI * fall.tilt).cos();
        if let Some(t) = &mut fall.rise {
            *t += h;
            tall = FLAT + (0.62 - FLAT) * smooth(*t / RISE);
        }
        let gap = spot.top + tall - self.hip[1];
        if gap > 0. {
            // From now on they go with what they lie on.
            self.carried = deck.map_or([0.; 3], |d| {
                let deck = &self.decks[d];
                deck.velocity_at(sub(
                    [x, spot.top, z],
                    deck.world([0.; 3], self.origin, ahead),
                ))
            });
        }
        let v = sub(self.velocity, self.carried);
        let mut force = [0.; 3];
        if gap > 0. {
            // Bodies do not bounce.
            let most = match fall.rise {
                None if v[1] > 0.3 => 0.8,
                None if v[1] > 0. => 1.5,
                _ => 7. * GRAVITY / g,
            };
            let n = (m * (g + 80. * gap - 18. * v[1])).clamp(0., most * m * g);
            let grip = match deck {
                Some(d) => self.decks[d].grip,
                None if ground.sample(x, z).snow_depth > 0.01 => 0.25,
                None => 0.55,
            };
            let slide = [v[0], 0., v[2]];
            let fast = norm(slide);
            let stop = (grip * n).min(m * fast / h);
            force = add(scale(spot.normal, n), scale(slide, -stop / fast.max(1e-9)));
            let back = scale(force, -h);
            match deck {
                Some(d) => self.decks[d].push(self.hip, back, self.origin, ahead),
                None => self.lay([x, spot.top, z], spot.normal, back),
            }
            self.books.feet = add(self.books.feet, scale(force, h));
        }
        let (blow, wade, wet) = self.around();
        let sunk = if self.wet.depth > 0. {
            ((self.wet.top - self.hip[1] + FLAT) / (2. * FLAT)).clamp(0., 1.)
        } else {
            0.
        };
        let lifted = water::lift(self.build.mass, sunk, g);
        let _ = wet;
        // The water holds a body that sinks or rises lying by its whole length.
        let broad = scale(water::drag(LYING, [0., -v[1], 0.]), sunk);
        let total = add(
            add(force, [0., lifted - m * g, 0.]),
            add(blow, add(wade, broad)),
        );
        self.velocity = add(self.velocity, scale(total, h / m));
        self.hip = add(self.hip, scale(self.velocity, h));
        self.books.wind = add(self.books.wind, scale(blow, h));
        self.books.water = add(
            self.books.water,
            scale(add(wade, add(broad, [0., lifted, 0.])), h),
        );
        self.books.weight = add(self.books.weight, [0., -m * g * h, 0.]);
        self.stirred = sub(self.stirred, scale(wade, h));
        self.pull = [0.; 2];

        // Water breaks the fall, and somebody it carries swims on from there.
        if self.floating && fall.tilt >= 1. && fall.time > 0.45 {
            let ahead = fall.way[0] * self.yaw.sin() + fall.way[1] * self.yaw.cos();
            self.swim = Swim {
                tilt: 0.5 * PI * ahead,
                ..Swim::default()
            };
            self.fall = None;
            return;
        }
        // Or they put their feet down where they float.
        let calm = norm(v) < 0.8 && fall.tilt >= 1. && (gap > -0.05 || sunk > 0.5);
        let eager = self.wish != [0.; 2] || self.intent.jump;
        if fall.rise.is_none() && calm && fall.time > if eager { 0.45 } else { 1.2 } {
            fall.rise = Some(0.);
        }
        self.fall = Some(fall);
        if fall.rise.is_some_and(|t| t > RISE) {
            self.fall = None;
            self.level = spot.floor();
            self.plant();
            self.settle(ground, ahead);
        }
        self.collide(ground, ahead, h);
    }

    pub(crate) fn lay(&mut self, at: Vec3, normal: Vec3, back: Vec3) {
        match self.laid.last_mut() {
            Some(l) => *l = (at, normal, add(l.2, back)),
            None => self.laid.push((at, normal, back)),
        }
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
            let low = [self.hip[0], base + STEP_UP, self.hip[2]];
            let Some(out) = self.decks[i].aside(low, 0.2, 1.1, self.origin, ahead) else {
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
