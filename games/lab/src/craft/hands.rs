//! What somebody on foot does with their hands: they take hold of a thing, carry it, drag or
//! roll what is too heavy, set it down and throw it. `oxel-bodies` does the forces, so they
//! feel what it weighs and what it runs into.
use super::{Helm, Shown};
use egui::Key;
use glam::{DMat3, DQuat, DVec3, dvec3};
use oxel_bodies::{Bodies, Grip};
use oxel_ground::{
    Domain,
    systems::{
        Body, Slot, params,
        params::{Params, Tuned, Walk as Tour},
        pieces::{Pieces, Shape},
    },
};
use oxel_walker::{Intent, Person, Touch};
use std::f64::consts::FRAC_1_SQRT_2;

params! {
    /// What the arms of somebody on foot can do.
    #[derive(Clone, Debug)]
    pub struct Arms {
        /// What both arms lift, carry and hold with. What weighs more is dragged or rolled.
        lift: f64 = 600., "strength to lift" [50.0..=5e4, "N", 10.];
        /// What they push and pull heavy things with, as far as the feet hold.
        push: f64 = 600., "strength to push" [50.0..=5e4, "N", 10.];
        /// The work of a throw. What is light flies further, up to the fastest throw.
        work: f64 = 220., "work of a throw" [10.0..=1e5, "J", 10.];
        /// No arm throws faster than this, however light the thing is.
        fastest: f64 = 13., "fastest throw" [1.0..=100., "m/s", 0.5];
        /// How long T is held down for the hardest throw.
        winds: f64 = 0.7, "time to wind up" [0.05..=3., "s", 0.05];
        /// How far from the hands a thing may be to take hold of it.
        reach: f64 = 0.55, "reach" [0.2..=3., "m", 0.05];
        /// Half-width below which fingers wrap tightly around a pole or bar.
        thin_grip: f64 = 0.08, "thin pole radius" [0.02..=0.2, "m", 0.01];
        /// Finger curl when wrapping a thin pole.
        wrap_curl: f64 = 0.95, "pole wrap curl" [0.2..=1.0, "", 0.05];
        /// Finger curl when pressing against a heavy dragged load.
        drag_curl: f64 = 0.35, "drag palm curl" [0.0..=1.0, "", 0.05];
    }
}
/// What both hands hold.
struct Load {
    body: Slot,
    mass: f64,
    /// Where they hold it, from its centre of mass in its axes.
    at: DVec3,
    /// Where that is to be now, from the hips, ahead of them along Z.
    to: DVec3,
    /// Where it is, and whether that is so close to the ground that they bend their knees.
    now: DVec3,
    low: bool,
    /// It rolls as it lies. They push it by its axle then, and their hands slide over it.
    rolls: bool,
    way: Way,
}
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// In the arms: where it goes and how it lies there, and half its size across, up and
    /// ahead.
    Lifted { to: DVec3, lies: DQuat, half: DVec3 },
    /// It stays on the ground, held by one place.
    Dragged,
}
#[derive(Clone, Copy)]
struct Swing {
    share: f64,
    elapsed: f64,
    speed: f64,
}
#[derive(Default)]
pub struct Hands {
    arms: Tuned<Arms>,
    bodies: Option<Bodies>,
    /// Whose hands they are, as the world knows them.
    pub own: Option<Slot>,
    load: Option<Load>,
    /// What they would take, and what it weighs.
    near: Option<(Slot, f64)>,
    /// Take hold or let go, and throw with this share of all they have.
    takes: bool,
    /// They want to take hold of something else, or have it already.
    pub spares: bool,
    throws: Option<f64>,
    wound: f64,
    swinging: Option<Swing>,
    /// What they threw has left. So many s their hands stay where they let go of it, which
    /// is from the hips, ahead of them along Z.
    after: (f64, [Touch; 2]),
    look: [f64; 2],
    own_eyes: bool,
    /// Length of the tick, s.
    pub span: f64,
}
/// Half the depth of a person, and so far from that a load is, m.
const CHEST: f64 = 0.24;
/// They hold a load no lower than this under the hips, and its middle no lower than that
/// over them, m.
const LAP: f64 = 0.35;
const WAIST: f64 = 0.1;
/// The hands go this fast with a load, m/s.
const RAISE: f64 = 1.3;
/// A load that hangs on something this far behind the hands slips out of them, m.
const SLIPS: f64 = 0.7;
/// Nobody can hold on to a place that is further than this from the hips, m.
const ARM: f64 = 1.25;
/// A load turns in the hands towards how it is to lie by no more than this at once, rad.
const TURNS: f64 = 0.7;
/// Hands are this far apart where a thing is wider, m.
const APART: f64 = 0.25;
/// Before a throw a load goes down by this much, and leaves the hands so much higher and
/// further ahead, m.
const DIPS: DVec3 = dvec3(0., -0.2, -0.07);
const LEAVES: DVec3 = dvec3(0., 0.2, 0.18);
/// What is no bigger than this to each side, m, and no heavier, kg, goes over the head and
/// leaves from there, as a throw-in does.
const HANDY: [f64; 2] = [0.2, 3.];
const OVER: [DVec3; 2] = [dvec3(0., 0.85, 0.30), dvec3(0., 0.75, 0.5)];
/// The swing takes this long, s. Then the hands stay ahead for a moment.
const SWING: f64 = 0.15;
const STAYS: f64 = 0.2;
/// Whoever carries something aims to turn no further ahead than this, rad, and waits for a
/// load that has come so far behind.
const LEADS: f64 = 0.35;
/// The feet hold against a throw for so many s.
const BRACE: f64 = 0.3;
/// Arms that hold something heavy are stretched by this at most, m. Whoever pulls more stops.
const STRETCH: f64 = 0.3;
/// The share of their pace at which people drag things.
const DRAGS: f64 = 0.8;
/// Lower than this over the soles hands only get with bent knees, m.
const LOW: f64 = 0.4;
/// Where the palms are on what they roll, from the hips.
const PALMS: DVec3 = dvec3(0., 0.1, 0.45);
/// What is so close to being straight under the hips they stand on, m.
const UNDER: f64 = 0.1;

impl Hands {
    pub fn launch(&mut self, bodies: &Bodies) {
        self.bodies = Some(bodies.clone());
    }
    pub fn params(&mut self, to: &mut Tour<'_>) {
        self.arms.params(to);
    }
    pub fn holds(&self) -> Option<Slot> {
        self.load.as_ref().map(|load| load.body)
    }
    pub fn relocate(&mut self) {
        (self.load, self.near, self.takes, self.after.0) = (None, None, false, 0.);
        self.cancel_throw();
    }
    /// Release any held physical load cleanly (e.g. when stepping up to a bench).
    pub fn drop_load(&mut self, world: &mut Domain) {
        if let (Some(bodies), Some(own)) = (&self.bodies, self.own)
            && self.load.is_some()
        {
            bodies.grip(world, own, None);
        }
        self.relocate();
    }
    fn cancel_throw(&mut self) {
        (self.throws, self.wound, self.swinging) = (None, 0., None);
    }
    /// The part of what pushes them in this tick, N s, that comes from what they drag.
    pub fn pulls(&self, push: DVec3) -> DVec3 {
        if self.load.as_ref().is_none_or(|l| l.way != Way::Dragged) {
            return DVec3::ZERO;
        }
        // No more than the arms have.
        let flat = dvec3(push.x, 0., push.z).clamp_length_max(self.arms.push * self.span);
        flat + DVec3::Y
            * push
                .y
                .clamp(-self.arms.lift * self.span, self.arms.lift * self.span)
    }
    /// What the player wants, and what the legs make of it with what the hands hold.
    pub fn steer(
        &mut self,
        helm: Option<&Helm>,
        who: &Person,
        mut intent: Intent,
        dt: f64,
    ) -> Intent {
        let Some(helm) = helm else {
            self.takes = false;
            self.cancel_throw();
            return intent;
        };
        (self.look, self.own_eyes) = (helm.look, helm.own_eyes);
        self.takes |= helm.tapped.has(Key::F);
        let Some(load) = &self.load else {
            return intent;
        };
        if helm.held.has(Key::T) || helm.tapped.has(Key::T) {
            self.wound = (self.wound + dt / self.arms.winds).min(1.);
        } else if self.wound > 0. {
            self.throws = Some(self.wound);
            self.wound = 0.;
        }
        match load.way {
            Way::Lifted { .. } => {
                // Slower the more it is of what they can lift.
                let part = (load.mass * who.gravity / self.arms.lift).min(1.);
                intent.go = intent.go.map(|v| v * (1. - 0.4 * part));
                intent.run &= part < 0.5;
                intent.crouch |= load.to.y < -0.3;
                if self.wound > 0. || self.throws.is_some() || self.swinging.is_some() {
                    // They turn to where it is to fly.
                    intent.face = Some(helm.look[0]);
                }
            }
            Way::Dragged => {
                // They keep their eyes on it, and go backwards when they pull.
                intent.run = false;
                intent.face = Some(who.yaw() + load.now.x.atan2(load.now.z));
                intent.crouch |= load.low;
                // No faster than it comes along.
                let lags = DQuat::from_rotation_y(who.yaw()) * (load.to - load.now);
                let [x, z] = intent.go;
                let apart = (x * lags.x + z * lags.z) / x.hypot(z).max(1e-9);
                let pace = if load.rolls { 1. } else { DRAGS };
                let share = pace * (1. - apart / STRETCH).clamp(0., 1.);
                intent.go = intent.go.map(|v| v * share);
            }
        }
        intent
    }
    /// Before the tick.
    pub fn act(&mut self, world: &mut Domain, who: &mut Person, dt: f64) {
        self.span = dt;
        let (Some(bodies), Some(own)) = (self.bodies.clone(), self.own) else {
            return;
        };
        let takes = std::mem::take(&mut self.takes) && !self.spares;
        let free = !who.lies() && !who.swims();
        self.near = None;
        if takes || !free {
            self.cancel_throw();
            self.after.0 = 0.;
        }
        if self.load.is_some() && (takes || !free) {
            self.load = None;
        } else if free && self.load.is_none() && !self.spares {
            let found = self.find(world, who, &bodies);
            self.near = found.as_ref().map(|(body, mass)| (body.0, *mass));
            if let (true, Some((body, mass))) = (takes, found) {
                self.load = self.take(world, who, body, mass);
            }
        }
        self.follow(world, who, &bodies);
        self.swing(world, who, &bodies, dt);
        if let (Some(load), Some(swing)) = (&self.load, self.swinging)
            && (swing.elapsed >= SWING || load.way == Way::Dragged)
        {
            let back = DQuat::from_rotation_y(-who.yaw());
            let turned = |v: [f64; 3]| (back * DVec3::from_array(v)).to_array();
            if let [Some(left), Some(right)] = self.touches(world, who, &bodies) {
                let stay = [left, right].map(|t| Touch {
                    at: turned(t.at),
                    palm: turned(t.palm),
                    along: turned(t.along),
                    curl: t.curl,
                });
                self.after = (STAYS, stay);
            }
            self.throw(world, who, &bodies, load, swing.share);
            self.load = None;
            self.cancel_throw();
        }
        let yaw = DQuat::from_rotation_y(who.yaw());
        let arms = &self.arms;
        let grip = self.load.as_mut().and_then(|load| {
            let state = bodies.state(world, load.body)?;
            let com = bodies.solid(world, load.body)?.centre_of_mass();
            let turn = hold(load, &state, world, who, (self.wound, self.swinging), dt)?;
            Some(Grip {
                body: load.body,
                at: (load.at + DVec3::from_array(com)).to_array(),
                to: (yaw * load.to).to_array(),
                turn: turn.map(|t| t.to_array()),
                lift: if load.rolls { 0. } else { arms.lift },
                push: arms.push,
                twist: 0.2 * arms.lift,
                meets: turn.is_none(),
            })
        });
        if grip.is_none() {
            self.load = None;
            self.cancel_throw();
        }
        who.hip_turn = self.load.as_ref().and_then(|load| {
            if load.way == Way::Dragged {
                return None;
            }
            // Use the missing sideways travel, even when the ball is up by the head.
            let lag = (load.now.x - load.to.x) / load.to.z.max(0.4);
            Some([
                (lag - LEADS).clamp(-LEADS, 0.),
                (lag + LEADS).clamp(0., LEADS),
            ])
        });
        bodies.grip(world, own, grip);
        who.hands = self.touches(world, who, &bodies);
        self.after.0 = (self.after.0 - dt).max(0.);
        if self.load.is_none() && self.after.0 > 0. && free {
            let turned = |v: [f64; 3]| (yaw * DVec3::from_array(v)).to_array();
            who.hands = self.after.1.map(|t| {
                Some(Touch {
                    at: turned(t.at),
                    palm: turned(t.palm),
                    along: turned(t.along),
                    curl: t.curl,
                })
            });
        }
    }
    /// Once T is let go the arms swing for a moment, and then it flies.
    fn swing(&mut self, world: &Domain, who: &Person, bodies: &Bodies, dt: f64) {
        let throws = self.throws.take();
        let Some(load) = &self.load else { return };
        if self.swinging.is_none() && throws.is_none() {
            return;
        }
        if bodies.stands(world, load.body) {
            self.cancel_throw();
        } else if let Some(swing) = &mut self.swinging {
            swing.elapsed += dt;
        } else if let Some(share) = throws {
            let speed = self.throw_impulse(who, load, share) / load.mass;
            self.swinging = Some(Swing {
                share,
                elapsed: 0.,
                speed,
            });
        }
    }
    /// What they held has broken: they go on with the part that is in their hands.
    fn follow(&mut self, world: &Domain, who: &Person, bodies: &Bodies) {
        let Some(load) = &self.load else { return };
        let held = self.own.and_then(|own| bodies.gripped(world, own));
        let Some(held) = held else { return };
        let Some(solid) = bodies.solid(world, held.body) else {
            return;
        };
        if held.body == load.body && solid.mass() == load.mass {
            return;
        }
        let mass = solid.mass();
        self.load = bodies
            .state(world, held.body)
            .and_then(|state| self.take(world, who, (held.body, state), mass));
        self.cancel_throw();
    }
    /// The thing that is closest to the hands, and what it weighs.
    fn find(&self, world: &Domain, who: &Person, bodies: &Bodies) -> Option<((Slot, Body), f64)> {
        let yaw = DQuat::from_rotation_y(who.yaw());
        // In front of the belly, and down before the feet.
        let hands = [dvec3(0., 0.1, 0.45), dvec3(0., -0.7, 0.5)].map(|p| yaw * p);
        let ports = world.ports();
        let forms = world.graph().look(&ports.pieces);
        let all = bodies.slots(world).into_iter().filter_map(|slot| {
            let (body, form) = (bodies.state(world, slot)?, forms.get(slot)?);
            let from = DVec3::from_array(body.at.relative_to(who.hips()));
            let size = form
                .iter()
                .map(|p| DVec3::from_array(p.at).length() + p.shape.reach());
            let size = size.fold(0., f64::max);
            if from.length() > size + 2. {
                return None;
            }
            let turn = DQuat::from_array(body.turn);
            if is_under(form, from, turn) {
                return None;
            }
            let spots = hands.iter().map(|hand| {
                let at = nearest(form, turn.inverse() * (*hand - from));
                (at, (from + turn * at).distance(*hand))
            });
            let (at, far) = spots.min_by(|a, b| a.1.total_cmp(&b.1))?;
            let spot = yaw.inverse() * (from + turn * at);
            // Not what is behind them.
            (far < self.arms.reach && spot.z > 0.1).then_some(((slot, body), far))
        });
        let (body, _) = all.min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((body, bodies.solid(world, body.0)?.mass()))
    }
    fn take(
        &self,
        world: &Domain,
        who: &Person,
        (body, state): (Slot, Body),
        mass: f64,
    ) -> Option<Load> {
        let ports = world.ports();
        let forms = world.graph().look(&ports.pieces);
        let back = DQuat::from_rotation_y(-who.yaw());
        let turn = back * DQuat::from_array(state.turn);
        let from = back * DVec3::from_array(state.at.relative_to(who.hips()));
        let stands = self.bodies.as_ref().is_some_and(|b| b.stands(world, body));
        if stands || mass * who.gravity > 0.9 * self.arms.lift {
            // As high over the ground as it does not tip over, and as arms go down.
            let form = forms.get(body)?;
            let deep = (DMat3::from_quat(turn).abs() * extent(form).1).z;
            // What stands in the ground they take at the height of their chest.
            let high = if stands {
                1.25
            } else {
                (1.3 * deep).clamp(0.42, 0.9)
            };
            let hand = dvec3(0., high - 0.95, 0.5);
            let at = nearest(form, turn.inverse() * (hand - from));
            return Some(Load {
                body,
                mass,
                at,
                to: from + turn * at,
                now: from + turn * at,
                low: false,
                rolls: false,
                way: Way::Dragged,
            });
        }
        let (middle, size) = extent(forms.get(body)?);
        let (lies, half) = lay(turn, size);
        let to = dvec3(0., WAIST.max(half.y - LAP), CHEST + half.z);
        Some(Load {
            body,
            mass,
            at: middle,
            to: from + turn * middle,
            now: from + turn * middle,
            low: false,
            rolls: false,
            way: Way::Lifted { to, lies, half },
        })
    }
    fn throw(
        &self,
        world: &mut Domain,
        who: &mut Person,
        bodies: &Bodies,
        load: &Load,
        share: f64,
    ) {
        let Some(state) = bodies.state(world, load.body) else {
            return;
        };
        let down = self.look[1];
        // Out of the own eyes to where they look and a little higher, or else in an arc that
        // is flatter the more the camera looks down.
        let up = match (load.way, self.own_eyes) {
            (Way::Dragged, _) => 0.,
            (_, true) => (0.12 - down).clamp(-0.6, 1.3),
            (_, false) => (0.75 - 0.6 * down).clamp(0.2, 1.1),
        };
        let yaw = who.yaw();
        let way = dvec3(yaw.sin() * up.cos(), up.sin(), yaw.cos() * up.cos());
        let gives = self.throw_impulse(who, load, share);
        // The swing gave it a part of that already.
        let had = if load.way == Way::Dragged {
            0.
        } else {
            let [x, y, z, ..] = state.twist;
            (dvec3(x, y, z) - DVec3::from_array(who.velocity())).dot(way) * load.mass
        };
        let gives = way * (gives - had.clamp(0., gives));
        bodies.grip(world, self.own.expect("only who is there throws"), None);
        // What stays on the ground they shove as high up as their chest is, so a drum falls.
        let at = if load.way == Way::Dragged {
            let chest = dvec3(yaw.sin(), 0., yaw.cos()) * 0.4 + DVec3::Y * 0.25;
            let from = DVec3::from_array(state.at.relative_to(who.hips()));
            let turn = DQuat::from_array(state.turn);
            let ports = world.ports();
            let forms = world.graph().look(&ports.pieces);
            let near = forms.get(load.body);
            near.map_or(DVec3::ZERO, |f| {
                turn * nearest(f, turn.inverse() * (chest - from))
            })
        } else {
            DVec3::ZERO
        };
        let at = state.at.translated(at.to_array());
        bodies.push(world, load.body, at, gives.to_array());
        let left = who.brace((-gives).to_array(), BRACE);
        who.shove(left, 0.);
    }
    fn throw_impulse(&self, who: &Person, load: &Load, share: f64) -> f64 {
        heave(
            self.arms.work * share,
            [load.mass, who.mass()],
            who.withstands(BRACE),
        )
        .min(self.arms.fastest * load.mass)
    }
    /// Where each hand is on what they hold, from the hips.
    fn touches(&self, world: &Domain, who: &Person, bodies: &Bodies) -> [Option<Touch>; 2] {
        let Some((load, state)) = self
            .load
            .as_ref()
            .and_then(|load| Some((load, bodies.state(world, load.body)?)))
        else {
            return [None; 2];
        };
        let yaw = DQuat::from_rotation_y(who.yaw());
        let turn = DQuat::from_array(state.turn);
        let from = DVec3::from_array(state.at.relative_to(who.hips()));
        let ports = world.ports();
        let forms = world.graph().look(&ports.pieces);
        let Some(form) = forms.get(load.body) else {
            return [None; 2];
        };
        [1., -1.].map(|side| {
            let (spot, palm, curl) = match load.way {
                Way::Lifted { half, .. } => {
                    let narrow = half.x < 1.5 * APART;
                    let thin = half.x.min(half.z) < self.arms.thin_grip;
                    // Flat on both sides, or from below under what is wider.
                    let own = if narrow {
                        dvec3(side * (half.x + 0.03), -0.3 * half.y, 0.)
                    } else {
                        dvec3(side * APART, -half.y - 0.03, -0.3 * half.z)
                    };
                    let palm = if narrow {
                        dvec3(-side, 0., 0.)
                    } else {
                        DVec3::Y
                    };
                    (
                        from + turn * load.at + yaw * own,
                        yaw * palm,
                        if thin { self.arms.wrap_curl } else { 0.25 },
                    )
                }
                Way::Dragged => {
                    let hold = if load.rolls {
                        yaw * PALMS
                    } else {
                        from + turn * load.at
                    };
                    let aim = hold + yaw * dvec3(side * 0.8 * APART, 0., 0.);
                    let near = nearest(form, turn.inverse() * (aim - from));
                    (from + turn * near, yaw * DVec3::Z, self.arms.drag_curl)
                }
            };
            Some(Touch {
                at: spot.to_array(),
                palm: palm.to_array(),
                along: [0.; 3],
                curl,
            })
        })
    }
    pub fn show(&self, shown: &mut Shown) {
        let kilos = |mass: f64| {
            if mass < 9.95 {
                format!("{mass:.1} kg")
            } else {
                format!("{mass:.0} kg")
            }
        };
        if let Some(load) = &self.load {
            let what = match load.way {
                Way::Lifted { .. } => "Carries",
                Way::Dragged => "Pushes",
            };
            shown.gauges.push((what, kilos(load.mass)));
        } else if let Some((_, mass)) = self.near {
            shown.gauges.push(("F takes", kilos(mass)));
        }
    }
}
/// The impulse, N s, that this much work gives a thing. Whoever throws it, the second mass,
/// goes back by what their feet do not hold, and that takes its share of the work.
fn heave(work: f64, [thing, own]: [f64; 2], held: f64) -> f64 {
    let firm = (2. * work * thing).sqrt();
    if firm <= held {
        return firm;
    }
    // J^2 / thing + (J - held)^2 / own = 2 work
    let ease = 1. / thing + 1. / own;
    let back = held / own;
    (back + (back * back + ease * (2. * work - held * back)).sqrt()) / ease
}
/// Whether something at a place from the hips is straight under them.
fn is_under(form: &Pieces, from: DVec3, turn: DQuat) -> bool {
    let soles = dvec3(0., -0.9, 0.);
    let near = from + turn * nearest(form, turn.inverse() * (soles - from));
    near.x.hypot(near.z) < UNDER
}
/// Where the hands go in this tick with what they hold, and how it is to lie. None once it
/// has slipped out of them.
fn hold(
    load: &mut Load,
    state: &Body,
    world: &Domain,
    who: &Person,
    (wound, swinging): (f64, Option<Swing>),
    dt: f64,
) -> Option<Option<DQuat>> {
    let yaw = DQuat::from_rotation_y(who.yaw());
    let turn = DQuat::from_array(state.turn);
    let from = yaw.inverse() * DVec3::from_array(state.at.relative_to(who.hips()));
    let now = from + yaw.inverse() * turn * load.at;
    match load.way {
        Way::Lifted { to, lies, half } => {
            if now.distance(load.to) > SLIPS {
                return None;
            }
            let handy = half.max_element() < HANDY[0] && load.mass < HANDY[1];
            let [back, ahead] = if handy {
                OVER
            } else {
                [to + DIPS, to + LEAVES]
            };
            let (to, fast) = match swinging {
                Some(swing) => {
                    let to = to.lerp(ahead, swing.share.sqrt());
                    // A light load must still be moving when the hands open.
                    let left = (SWING - swing.elapsed).max(dt);
                    let pace = (to - load.to).length() / left;
                    (to, pace.min(swing.speed))
                }
                None if wound > 0. => (to.lerp(back, wound.sqrt()), 1.5 * RAISE),
                None => (to, RAISE),
            };
            load.to += (to - load.to).clamp_length_max(fast * dt);
            let lies = yaw * lies;
            let off = turn.angle_between(lies);
            let share = if off > TURNS { TURNS / off } else { 1. };
            load.now = now;
            Some(Some(turn.slerp(lies, share)))
        }
        Way::Dragged => {
            let ports = world.ports();
            let forms = world.graph().look(&ports.pieces);
            let form = forms.get(load.body)?;
            // They got onto it.
            if is_under(form, yaw * from, turn) {
                return None;
            }
            load.rolls = rolls(form, turn);
            // Arms that are half bent, straight ahead.
            let (now, far, to) = if load.rolls {
                load.at = DVec3::ZERO;
                let skin = nearest(form, turn.inverse() * (yaw * (PALMS - from)));
                let skin = from + yaw.inverse() * turn * skin;
                (from, skin.length(), from.z + PALMS.z - skin.z)
            } else {
                (now, now.length(), load.to.z.clamp(0.4, 0.62))
            };
            if far > ARM {
                return None;
            }
            let to = dvec3(0., 0., to);
            let flat = dvec3(load.to.x, 0., load.to.z);
            load.to = flat + (to - flat).clamp_length_max(RAISE * dt) + DVec3::Y * now.y;
            let soles = who.soles().map(|s| s.at.relative_to(who.hips())[1]);
            let soles = soles[0].min(soles[1]);
            (load.now, load.low) = (now, !load.rolls && now.y - soles < LOW);
            Some(None)
        }
    }
}
/// The place on the surface of something, or in it, that is closest to a point. Both count
/// from its centre of mass in its axes.
pub(super) fn nearest(form: &Pieces, to: DVec3) -> DVec3 {
    let spots = form.iter().map(|piece| {
        let (at, turn) = (DVec3::from_array(piece.at), DQuat::from_array(piece.turn));
        let p = turn.inverse() * (to - at);
        let round = |y: f64, radius: f64| {
            let flat = dvec3(p.x, 0., p.z).clamp_length_max(radius);
            dvec3(flat.x, y, flat.z)
        };
        let own = match &piece.shape {
            Shape::Ball { radius } => p.clamp_length_max(*radius),
            Shape::Cylinder { radius, half } => round(p.y.clamp(-half, *half), *radius),
            Shape::Capsule { radius, half } => {
                let core = dvec3(0., p.y.clamp(-half, *half), 0.);
                core + (p - core).clamp_length_max(*radius)
            }
            Shape::Cuboid { .. } | Shape::Hull { .. } => {
                let [low, high] = piece.shape.bounds().map(DVec3::from_array);
                p.clamp(low, high)
            }
        };
        at + turn * own
    });
    let near = spots.min_by(|a, b| a.distance(to).total_cmp(&b.distance(to)));
    near.unwrap_or_default()
}
/// The middle of the box around something and half its size.
fn extent(form: &Pieces) -> (DVec3, DVec3) {
    let (mut low, mut high) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
    for piece in form.iter() {
        let [a, b] = piece.shape.bounds().map(DVec3::from_array);
        let turn = DQuat::from_array(piece.turn);
        let at = DVec3::from_array(piece.at) + turn * (0.5 * (a + b));
        let half = DMat3::from_quat(turn).abs() * (0.5 * (b - a));
        (low, high) = (low.min(at - half), high.max(at + half));
    }
    (0.5 * (low + high), 0.5 * (high - low))
}
/// Of all ways in which its sides lie straight before them the one that takes the least
/// turning, and half its size then. What is long lies across.
fn lay(turn: DQuat, half: DVec3) -> (DQuat, DVec3) {
    let long = half.max_element();
    let slender = long > 2. * (half.element_sum() - long - half.min_element());
    let all = DVec3::AXES.into_iter().flat_map(|x| {
        DVec3::AXES
            .into_iter()
            .filter(move |y| x.dot(*y) == 0.)
            .flat_map(move |y| [1., -1.].map(|s| (x * s, y)))
            .flat_map(|(x, y)| [1., -1.].map(|s| (x, y * s)))
    });
    let ways = all.map(|(x, y)| {
        let lies = DMat3::from_cols(x, y, x.cross(y));
        let size = lies.abs() * half;
        let lies = DQuat::from_mat3(&lies);
        let sticks = (size.y.max(size.z) - size.x) / long;
        let askew = if slender { 3. * sticks.max(0.) } else { 0. };
        (lies, size, turn.angle_between(lies) + askew)
    });
    let best = ways.min_by(|a, b| a.2.total_cmp(&b.2));
    let (lies, size, _) = best.expect("a box has sides");
    (lies, size)
}
/// Whether it rolls on the ground as it lies.
pub(super) fn rolls(form: &Pieces, turn: DQuat) -> bool {
    let sizes = form.iter().max_by(|a, b| {
        let [a, b] = [a, b].map(|p| p.shape.reach());
        a.total_cmp(&b)
    });
    sizes.is_some_and(|piece| match piece.shape {
        Shape::Ball { .. } => true,
        Shape::Cylinder { .. } | Shape::Capsule { .. } => {
            let axis = turn * DQuat::from_array(piece.turn) * DVec3::Y;
            axis.y.abs() < FRAC_1_SQRT_2
        }
        Shape::Cuboid { .. } | Shape::Hull { .. } => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::{Card, Craft, Keys, Moves, bumps::Bumps};
    use oxel_bodies::{Pose, Rod, Section, Solid, Stuff};
    use oxel_ground::{
        Column, Controls, Guest, Location,
        systems::{Push, pieces::Piece},
    };
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    /// Somebody at the origin who looks along Z, with one thing before them.
    struct Play {
        world: Domain,
        bodies: Bodies,
        bumps: Bumps,
        crafts: Vec<(&'static Card, Box<dyn Craft>)>,
        thing: Slot,
        dt: f64,
        fell: bool,
        /// The furthest that the thing was from straight ahead of them, rad.
        askew: f64,
    }
    impl Play {
        fn new(solid: Solid, pose: Pose, rate: f64) -> Self {
            let firm = |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
            let mut world = Domain::new_box(firm, [[-6., -9.], [6., 15.]]);
            let bodies = Bodies::join(&mut world);
            let thing = bodies.add(&mut world, solid, pose);
            let card = Card::find("person").unwrap();
            let mut who = (card.build)();
            who.launch(&mut world, &bodies);
            who.place(&mut world, Location::ZERO, 0.);
            let mut play = Self {
                world,
                bodies,
                bumps: Bumps::default(),
                crafts: vec![(card, who)],
                thing,
                dt: 1. / rate,
                fell: false,
                askew: 0.,
            };
            play.go(0., &[], 0.5);
            play
        }
        /// Keys held for so many seconds.
        fn go(&mut self, throttle: f64, keys: &[Key], seconds: f64) {
            for tick in 0..(seconds / self.dt).round().max(1.) as usize {
                let held: Keys = keys.iter().copied().collect();
                let helm = Helm {
                    controls: Controls {
                        throttle,
                        ..Controls::default()
                    },
                    held,
                    tapped: if tick == 0 { held } else { Keys::default() },
                    ..Helm::default()
                };
                let who = &mut self.crafts[0].1;
                who.steer(Some(&helm), self.dt);
                who.act(&mut self.world, self.dt);
                self.bumps.meet(&mut self.world, &mut self.crafts);
                let mut met = self.bumps.guests(&mut self.crafts);
                let focus = met[0].at();
                let mut guests: Vec<&mut (dyn Guest + Send)> =
                    met.iter_mut().map(|m| m as _).collect();
                self.world
                    .step_among(self.dt, Controls::default(), Some(focus), &mut guests);
                let off = self.thing() - self.who();
                let angle = (off.x.atan2(off.z) - self.yaw() + PI).rem_euclid(TAU) - PI;
                self.askew = self.askew.max(angle.abs());
                self.fell |= self.gauge("Gait").as_deref() == Some("down");
                if std::env::var_os("TRACE").is_some()
                    && tick % ((0.1 / self.dt).round() as usize).max(1) == 0
                {
                    let shown = self.crafts[0].1.show(&self.world);
                    eprintln!(
                        "{throttle} {keys:?} who {:.2?} v {:.2?} thing {:.2?} {:?}",
                        shown.at.relative_to(Location::ZERO),
                        shown.velocity,
                        self.thing(),
                        shown.gauges
                    );
                }
            }
        }
        fn gauge(&self, name: &str) -> Option<String> {
            let shown = self.crafts[0].1.show(&self.world);
            let mut all = shown.gauges.into_iter();
            all.find(|g| g.0 == name).map(|g| g.1)
        }
        fn yaw(&self) -> f64 {
            let [_, sin, _, cos] = self.crafts[0].1.show(&self.world).turn;
            2. * sin.atan2(cos)
        }
        fn who(&self) -> DVec3 {
            let shown = self.crafts[0].1.show(&self.world);
            DVec3::from_array(shown.at.relative_to(Location::ZERO))
        }
        fn thing(&self) -> DVec3 {
            let state = self.bodies.state(&self.world, self.thing).unwrap();
            DVec3::from_array(state.at.relative_to(Location::ZERO))
        }
    }
    const RATES: [f64; 3] = [15., 60., 240.];
    fn crate_of(mass: f64, half: [f64; 3]) -> Solid {
        Solid::new(Shape::cuboid(half), 1.).weighing(mass)
    }

    #[test]
    fn they_carry_a_crate_and_set_it_down() {
        for rate in RATES {
            let half = [0.4, 0.25, 0.4];
            let at = Pose::at(Location::new(0.1, 0.251, 0.75)).turned([0., 1., 0.], 0.2);
            let mut play = Play::new(crate_of(45., half), at, rate);
            assert_eq!(play.gauge("F takes").as_deref(), Some("45 kg"));
            play.go(0., &[Key::F], 0.1);
            play.go(0., &[], 1.5);
            let (who, thing) = (play.who(), play.thing());
            assert!(
                thing.y > 0.8 && (thing - who).x.abs() < 0.1,
                "at {rate} Hz it is at {thing} and they are at {who}"
            );
            play.go(1., &[], 3.);
            play.go(0., &[], 0.5);
            let (who, thing) = (play.who(), play.thing());
            assert!(
                who.z > 2. && thing.y > 0.8 && (0.4..0.9).contains(&(thing.z - who.z)),
                "at {rate} Hz they walked to {who} with it at {thing}"
            );
            assert_eq!(play.gauge("Carries").as_deref(), Some("45 kg"));
            play.go(0., &[Key::F], 0.1);
            play.go(0., &[], 2.);
            let thing = play.thing();
            assert!(
                (thing.y - 0.25).abs() < 0.03,
                "at {rate} Hz it is at {thing}"
            );
            assert!(!play.fell, "they fell at {rate} Hz");
        }
    }
    #[test]
    fn who_turns_waits_for_the_load() {
        for rate in RATES {
            for mass in [0.43, 12., 45.] {
                let at = Pose::at(Location::new(0., 0.141, 0.6));
                let mut play = Play::new(crate_of(mass, [0.25, 0.14, 0.18]), at, rate);
                play.go(0., &[Key::F], 0.1);
                play.go(0., &[], 1.2);
                for (direction, keys) in [(-1., &[][..]), (1., &[Key::ShiftLeft][..])] {
                    play.askew = 0.;
                    play.go(direction, keys, 2.);
                    let aim = if direction < 0. { PI } else { 0. };
                    let first = (play.yaw().abs() - aim).abs();
                    play.go(direction, keys, 1.);
                    let final_aim = (play.yaw().abs() - aim).abs();
                    assert!(
                        first < FRAC_PI_2 && final_aim < PI - 3.,
                        "{mass} kg at {rate} Hz: {first} rad after 2 s, {final_aim} after 3 s"
                    );
                    assert!(
                        play.askew < 0.5 && !play.fell && play.gauge("Carries").is_some(),
                        "{mass} kg come {} rad behind at {rate} Hz",
                        play.askew
                    );
                }
            }
        }
    }
    #[test]
    fn they_come_to_rest_before_a_crate_that_stands_askew() {
        for rate in RATES {
            let at = Pose::at(Location::new(0.25, 0.301, 0.85)).turned([0., 1., 0.], 0.5);
            let mut play = Play::new(crate_of(65., [0.35, 0.3, 0.35]), at, rate);
            play.go(0., &[Key::F], 0.1);
            assert_eq!(play.gauge("Pushes").as_deref(), Some("65 kg"));
            play.go(0., &[], 2.);
            let (yaw, who) = (play.yaw(), play.who());
            play.go(0., &[], 1.);
            let (turns, goes) = ((play.yaw() - yaw).abs(), play.who().distance(who));
            assert!(
                turns < 0.03 && goes < 0.03 && !play.fell,
                "at {rate} Hz they turn by {turns} rad and go {goes} m on the spot"
            );
        }
    }
    #[test]
    fn nobody_takes_what_they_stand_on() {
        let at = Pose::at(Location::new(0., 0.201, 0.1));
        let mut play = Play::new(crate_of(200., [0.75, 0.2, 0.75]), at, 60.);
        play.go(0., &[], 0.5);
        assert!(play.who().y > 0.35, "they stand at {}", play.who());
        assert_eq!(play.gauge("F takes"), None);
        play.go(0., &[Key::F], 0.1);
        play.go(0., &[], 0.5);
        assert_eq!(play.gauge("Pushes"), None);
        assert!(play.who().y > 0.35, "they fell to {}", play.who());
    }
    #[test]
    fn who_breaks_a_pole_carries_what_came_off() {
        for rate in RATES {
            let aside = Pose::at(Location::new(-4., 0.151, 0.));
            let mut play = Play::new(crate_of(10., [0.2, 0.15, 0.15]), aside, rate);
            let pole = Rod::new(Stuff::WOOD, Section::round(0.014), 2.);
            let foot = Location::new(0., 0., 0.6);
            let turn = DQuat::IDENTITY.to_array();
            let slot = (play.bodies).plant(&mut play.world, pole, foot, 0.4, turn);
            let whole = play.bodies.solid(&play.world, slot).unwrap().mass();
            play.go(0., &[], 0.1);
            play.go(0., &[Key::F], 0.1);
            assert!(
                play.gauge("Pushes").is_some(),
                "they do not hold it at {rate} Hz"
            );
            play.go(0., &[Key::T], 0.15);
            play.go(0., &[], 0.3);
            play.go(-1., &[], 3.);
            let part = play
                .gauge("Carries")
                .expect("it broke and they have a part");
            let part: f64 = part.trim_end_matches(" kg").parse().unwrap();
            assert!(
                part > 0. && part < whole,
                "{part} kg of {whole} kg at {rate} Hz"
            );
        }
    }
    /// A bump from behind while they hold something.
    #[test]
    fn a_blow_still_knocks_over_who_pulls_at_a_crate() {
        let at = Pose::at(Location::new(0., 0.301, 0.85));
        let mut play = Play::new(crate_of(65., [0.35, 0.3, 0.35]), at, 60.);
        play.go(0., &[Key::F], 0.1);
        let Moves::Itself(mover) = play.crafts[0].1.moves() else {
            panic!("somebody on foot moves themselves");
        };
        mover.shove(
            0,
            Push {
                axes: 0,
                six: [400., 0., 0., 0., 0., 0.],
            },
        );
        play.go(0., &[], 0.5);
        assert!(play.fell);
    }
    #[test]
    fn a_throw_gives_no_more_than_the_work_in_it() {
        for thing in [0.4, 10., 65., 350., 1000.] {
            for held in [0., 165., 1e4] {
                let gives = heave(220., [thing, 80.], held);
                let back = (gives - held).max(0.);
                let all = 0.5 * (gives * gives / thing + back * back / 80.);
                assert!(
                    (all / 220. - 1.).abs() < 1e-9,
                    "{thing} kg, {held} N s: {all} J"
                );
            }
        }
    }
    #[test]
    fn hands_find_the_nearest_place_and_the_least_turn() {
        let side = DQuat::from_rotation_z(FRAC_PI_2);
        let form = Pieces::new([
            Piece::new(Shape::cuboid([0.5, 0.1, 0.1])).at([0., 1., 0.]),
            Piece {
                turn: side.to_array(),
                ..Piece::new(Shape::Cylinder {
                    radius: 0.2,
                    half: 0.6,
                })
            },
        ]);
        let near = nearest(&form, dvec3(0.3, 0., 2.));
        assert!(near.distance(dvec3(0.3, 0., 0.2)) < 1e-9, "{near}");
        let near = nearest(&form, dvec3(2., 1.05, 0.));
        assert!(near.distance(dvec3(0.5, 1.05, 0.)) < 1e-9, "{near}");
        let (middle, half) = extent(&form);
        assert!(middle.distance(dvec3(0., 0.45, 0.)) < 1e-9, "{middle}");
        assert!(half.distance(dvec3(0.6, 0.65, 0.2)) < 1e-9, "{half}");
        // A board that points ahead goes across, a box stays as it is but for the rest.
        let (lies, size) = lay(DQuat::from_rotation_y(0.2), dvec3(0.1, 0.02, 0.8));
        assert!(size.x == 0.8, "{size} at {lies}");
        let (lies, _) = lay(DQuat::from_rotation_y(0.2), dvec3(0.3, 0.3, 0.3));
        assert!(lies.angle_between(DQuat::IDENTITY) < 1e-6, "{lies}");
    }
    #[test]
    fn what_they_throw_flies_as_far_at_any_rate() {
        let far = RATES.map(|rate| {
            let at = Pose::at(Location::new(0., 0.151, 0.6));
            let mut play = Play::new(crate_of(10., [0.2, 0.15, 0.15]), at, rate);
            play.go(0., &[Key::F], 0.1);
            play.go(0., &[], 1.2);
            play.go(0., &[Key::T], 0.8);
            play.go(0., &[], 0.1);
            let mut last = play.thing();
            while last.y > 0.35 {
                play.go(0., &[], play.dt);
                last = play.thing();
            }
            assert!(!play.fell, "they fell at {rate} Hz");
            last.z - play.who().z
        });
        println!("{far:.2?} m");
        assert!(far.iter().all(|f| (3.5..7.).contains(f)), "{far:?} m");
        assert!((far[0] / far[2] - 1.).abs() < 0.1, "{far:?} m");
    }
    #[test]
    fn the_ball_goes_overhead_before_it_flies() {
        for rate in RATES {
            let ball = Solid::new(Shape::ball(0.11), 1.).weighing(0.43);
            let at = Pose::at(Location::new(0., 0.111, 0.62));
            let mut play = Play::new(ball, at, rate);
            play.go(0., &[Key::F], 0.1);
            play.go(0., &[], 1.2);
            let carried = play.thing();
            play.go(0., &[Key::T], 0.8);
            let overhead = play.thing();
            assert!(
                overhead.y > carried.y + 0.4,
                "at {rate} Hz the ball went from {carried} to {overhead}"
            );
            assert!(play.gauge("Carries").is_some());
            play.go(0., &[], 0.4);
            assert!(
                play.thing().z > overhead.z + 1. && play.gauge("Carries").is_none(),
                "at {rate} Hz the ball went from {overhead} to {}",
                play.thing()
            );
        }
    }
    #[test]
    fn a_heavy_crate_leaves_the_hands_on_a_short_or_long_throw() {
        for rate in RATES {
            for seconds in [0.07, 0.8] {
                let at = Pose::at(Location::new(0., 0.251, 0.7));
                let mut play = Play::new(crate_of(45., [0.4, 0.25, 0.4]), at, rate);
                play.go(0., &[Key::F], 0.1);
                play.go(0., &[], 1.2);
                play.go(0., &[Key::T], seconds);
                let wound = play.thing();
                assert!(play.gauge("Carries").is_some());
                play.go(0., &[], 0.4);
                assert!(
                    play.thing().z > wound.z + 0.05 && play.gauge("Carries").is_none(),
                    "at {rate} Hz after winding for {seconds} s it went from {wound} to {}",
                    play.thing()
                );
            }
        }
    }
    #[test]
    fn they_drag_what_is_too_heavy_and_roll_a_drum() {
        for rate in RATES {
            let at = Pose::at(Location::new(0., 0.301, 0.85));
            let mut play = Play::new(crate_of(65., [0.35, 0.3, 0.35]), at, rate);
            play.go(0., &[Key::F], 0.1);
            assert_eq!(play.gauge("Pushes").as_deref(), Some("65 kg"));
            let start = play.thing();
            play.go(-1., &[], 3.);
            let back = play.thing();
            assert!(
                back.z < start.z - 1.,
                "at {rate} Hz it went from {start} to {back}"
            );
            play.go(1., &[], 3.);
            let away = play.thing();
            assert!(
                away.z > back.z + 1.,
                "at {rate} Hz it went from {back} to {away}"
            );
            assert!(!play.fell, "they fell at {rate} Hz");

            let drum = Solid::new(
                Shape::Cylinder {
                    radius: 0.29,
                    half: 0.44,
                },
                1.,
            );
            let at = Pose::at(Location::new(0., 0.291, 0.8)).turned([0., 0., 1.], FRAC_PI_2);
            let mut play = Play::new(drum.weighing(70.), at, rate);
            play.go(0., &[Key::F], 0.1);
            let start = play.thing();
            play.go(1., &[], 3.);
            let away = play.thing();
            assert!(
                away.z > start.z + 2.,
                "at {rate} Hz it rolled from {start} to {away}"
            );
            assert!(!play.fell, "they fell at {rate} Hz");
        }
    }
}
