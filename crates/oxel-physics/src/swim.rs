//! A walker that also wades, swims at the surface and dives (SPEC 5.13,
//! water in 5.17): modes with hysteresis, buoyancy, drag, currents, a way out
//! onto low ledges, and a breath meter that drowns through `Damages`.
//!
//! [`Swimmer`] wraps a [`Walker`] and adds its water state beside it, so a
//! game without water keeps calling [`Walker::step`] and dumps exactly what it
//! did before.

use glam::DVec3;
use oxel_core::{CameraState, Damages, EntityKey, TICK_DT, Water, libm};
use serde::{Deserialize, Serialize};

use crate::{Gait, Gaits, Physics, Stride, Walker};

/// How a swimmer moves: on land, through shallow water, at the surface or under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaterMode {
    /// On land, or in water below [`Swims::wade`]: an ordinary walk.
    #[default]
    Walking,
    /// Feet deeper than [`Swims::wade`] (about the knees): walking, slowed.
    Wading,
    /// Feet deeper than [`Swims::swim`] (about the chest): floating at the
    /// surface with the head out, swimming horizontally.
    Swimming,
    /// Under the surface, swimming freely along the look.
    Diving,
}

/// One tick of input: the walk, plus the water's own actions, which a game
/// maps from its actions like the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stroke {
    /// The look, toggle, walk directions and gait keys, as on land.
    pub stride: Stride,
    /// Swim up while held (diving).
    pub ascend: bool,
    /// Swim down while held; at the surface it dives.
    pub descend: bool,
    /// Dive from the surface.
    pub dive: bool,
}

/// A game's water tuning. Depths are of the feet below the surface, in
/// metres; speeds in m/s; rates per second, advanced per tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swims {
    /// Feet deeper than this wade (about knee deep).
    pub wade: f64,
    /// Feet deeper than this swim (about chest deep).
    pub swim: f64,
    /// Where the feet float while swimming: deep enough to hold the head out.
    pub float: f64,
    /// Hysteresis: a mode is left only this far back past the depth that
    /// entered it, so bobbing at a threshold doesn't flicker.
    pub band: f64,
    /// Wading speed as a fraction of the gait's.
    pub wade_scale: f64,
    /// Swimming speed with walk held.
    pub slow: f64,
    /// Swimming speed by default.
    pub stroke: f64,
    /// Swimming speed while sprinting.
    pub fast: f64,
    /// Speed of ascending and descending, and the most buoyancy pushes.
    pub rise: f64,
    /// Sinking speed of an idle diver.
    pub sink: f64,
    /// Downward speed a dive starts with.
    pub kick: f64,
    /// Drag: how fast the velocity relative to the water approaches what
    /// the input asks (per second).
    pub drag: f64,
    /// Buoyancy: vertical speed per metre the feet are off [`Swims::float`].
    pub buoyancy: f64,
    /// Swimming forward while looking down more than this (radians) dives.
    pub dive_pitch: f64,
    /// A swimmer pushing into a ledge climbs out when its top is no more
    /// than this above the surface.
    pub exit: f64,
    /// Full breath, in seconds under water.
    pub breath: f64,
    /// Seconds of breath regained per second with the head out.
    pub refill: f64,
    /// Ticks under water with no breath left between drowning damages.
    pub drown_every: u32,
    /// Health each drowning damage takes.
    pub drown_damage: u32,
}

impl Default for Swims {
    /// Wade past 0.5 m, swim past 1.25 m, float with the feet 1.45 m down
    /// (eyes 0.15 m out for a 1.6 m eye height), a 0.1 m band; wading at 60%
    /// of the gait's speed; swimming at 0.8, 1.4 and 2.2 m/s (walk, default,
    /// sprint); rising at 1.2, sinking idle at 0.15, a dive kick of 1.0 m/s;
    /// drag 4/s and buoyancy 2/s; diving when swimming forward while looking
    /// more than about 29 degrees down; ledges up to 0.35 m above the surface
    /// climbed out onto; 30 s of breath refilling at 10 s/s; 10 damage every
    /// second at no breath.
    fn default() -> Self {
        Self {
            wade: 0.5,
            swim: 1.25,
            float: 1.45,
            band: 0.1,
            wade_scale: 0.6,
            slow: 0.8,
            stroke: 1.4,
            fast: 2.2,
            rise: 1.2,
            sink: 0.15,
            kick: 1.0,
            drag: 4.0,
            buoyancy: 2.0,
            dive_pitch: 0.5,
            exit: 0.35,
            breath: 30.0,
            refill: 10.0,
            drown_every: 60,
            drown_damage: 10,
        }
    }
}

impl Swims {
    /// The swimming speed for `gait`.
    pub fn speed(&self, gait: Gait) -> f64 {
        match gait {
            Gait::Idle => 0.0,
            Gait::Walk => self.slow,
            Gait::Run => self.stroke,
            Gait::Sprint => self.fast,
        }
    }
}

/// A walker in water: the walker, its mode, its velocity through the water
/// and its breath. Games keep it in the player's component and dump it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swimmer {
    /// The walker: body, camera rig, heading, gait and stamina.
    pub walker: Walker,
    /// The mode after the last step, for animation.
    pub mode: WaterMode,
    /// Velocity relative to the water in m/s while swimming or diving; zero otherwise.
    pub velocity: DVec3,
    /// The speed through the water of the last step in m/s (the length of
    /// `velocity`), for animation.
    pub speed: f64,
    /// Seconds of breath left, from 0 to [`Swims::breath`].
    pub breath: f64,
    /// The eyes were under water after the last step.
    pub head_under: bool,
    /// Ticks spent under water with no breath left, while it lasts.
    pub drowning: u32,
    /// Drowning damage not yet handed to [`Swimmer::drown`].
    pub owed: u32,
}

impl Swimmer {
    /// A swimmer with full breath, walking until its first step finds water.
    pub fn new(walker: Walker, swims: &Swims) -> Self {
        Self {
            walker,
            mode: WaterMode::Walking,
            velocity: DVec3::ZERO,
            speed: 0.0,
            breath: swims.breath,
            head_under: false,
            drowning: 0,
            owed: 0,
        }
    }

    /// Steps one tick. Applies the look and toggle and picks the gait as
    /// [`Walker::step`] does; then dives if asked at the surface, moves by
    /// the mode, settles the mode for the new depth, turns the body and
    /// updates the camera, and finally breathes. Out of water this is
    /// exactly [`Walker::step`].
    pub fn step(
        &mut self,
        physics: &mut Physics,
        water: &Water,
        stroke: &Stroke,
        gaits: &Gaits,
        swims: &Swims,
        turn: f64,
    ) -> CameraState {
        if self.walker.is_climbing() {
            self.walker
                .move_walker(physics, &stroke.stride, DVec3::ZERO);
            return self.walker.finish(physics, DVec3::ZERO, 0.0);
        }
        let stride = &stroke.stride;
        let wish = self.walker.turn_look(stride);
        // Ascend and descend move only a diver: at the surface ascend does
        // nothing, and descend dives before the move.
        let diving =
            self.mode == WaterMode::Diving || (self.mode == WaterMode::Swimming && stroke.descend);
        let moving = wish != DVec3::ZERO || (diving && (stroke.ascend || stroke.descend));
        let pace = self.walker.pace(stride, moving, gaits);
        if self.mode == WaterMode::Swimming
            && (stroke.dive
                || stroke.descend
                || (stride.forward && self.walker.rig.pitch() < -swims.dive_pitch))
        {
            self.mode = WaterMode::Diving;
            self.velocity.y = self.velocity.y.min(-swims.kick);
        }
        let before = self.walker.body.feet;
        let walk = wish.normalize_or_zero() * pace * TICK_DT;
        let blocked = match self.mode {
            WaterMode::Walking => {
                self.walker.move_walker(physics, stride, walk);
                false
            }
            WaterMode::Wading => {
                let walk = walk * swims.wade_scale;
                self.walker.move_walker(physics, stride, walk);
                stalled(walk, self.walker.body.feet - before)
            }
            WaterMode::Swimming | WaterMode::Diving => self.swim(physics, water, stroke, swims),
        };
        let swimming_on = matches!(self.mode, WaterMode::Swimming | WaterMode::Wading);
        if blocked && swimming_on && wish != DVec3::ZERO {
            self.climb_out(physics, water, wish.normalize(), swims);
        }
        self.settle(water, before, swims);
        self.speed = self.velocity.length();
        let camera = self.walker.finish(physics, wish, turn);
        self.breathe(water, swims);
        camera
    }

    /// Moves a floating body: its velocity approaches what the input asks
    /// (horizontal at the surface with buoyancy toward the floating depth,
    /// along the look under water) at the drag rate, and the current carries
    /// it. Returns whether something stopped its horizontal movement.
    fn swim(
        &mut self,
        physics: &mut Physics,
        water: &Water,
        stroke: &Stroke,
        swims: &Swims,
    ) -> bool {
        let w = &mut self.walker;
        let feet = w.body.feet;
        let (depth, current) = water
            .at(feet)
            .map_or((0.0, DVec3::ZERO), |a| (a.depth, a.current));
        let speed = swims.speed(w.gait);
        let (yaw, pitch) = (w.rig.yaw(), w.rig.pitch());
        let stride = &stroke.stride;
        let target = if self.mode == WaterMode::Swimming {
            let forward = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw));
            let right = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
            let along = keys(stride, forward, right).normalize_or_zero() * speed;
            let up = ((depth - swims.float) * swims.buoyancy).clamp(-swims.rise, swims.rise);
            DVec3::new(along.x, up, along.z)
        } else {
            let look = DVec3::new(
                -libm::sin(yaw) * libm::cos(pitch),
                libm::sin(pitch),
                -libm::cos(yaw) * libm::cos(pitch),
            );
            let right = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
            let dir = keys(stride, look, right);
            let rise = f64::from(u8::from(stroke.ascend)) - f64::from(u8::from(stroke.descend));
            let mut t = dir.normalize_or_zero() * speed;
            t.y += rise * swims.rise;
            if dir == DVec3::ZERO && rise == 0.0 {
                t.y = -swims.sink;
            }
            t
        };
        let k = 1.0 - libm::exp(-swims.drag * TICK_DT);
        self.velocity += (target - self.velocity) * k;
        let desired = (self.velocity + current) * TICK_DT;
        let moved = physics.move_swimmer(w.body.capsule, feet, desired);
        let went = moved.feet - feet;
        w.body.feet = moved.feet;
        w.body.grounded = moved.grounded;
        // What the world allowed is the new velocity: a wall or the bottom stops it.
        self.velocity = went / TICK_DT - current;
        w.body.fall = self.velocity.y;
        stalled(DVec3::new(desired.x, 0.0, desired.z), went)
    }

    /// Climbs out onto a ledge ahead whose top is within [`Swims::exit`] of
    /// the surface: lifts the body there, moves it onto the ledge and sets it
    /// down, if it fits all the way.
    fn climb_out(&mut self, physics: &mut Physics, water: &Water, dir: DVec3, swims: &Swims) {
        let body = self.walker.body;
        let Some(at) = water.at(body.feet) else {
            return;
        };
        let lifted = DVec3::new(body.feet.x, at.surface + swims.exit, body.feet.z);
        if physics.overlaps_capsule(body.capsule, lifted) {
            return;
        }
        let reach = body.capsule.radius * 2.0 + 0.1;
        let ahead = physics.move_swimmer(body.capsule, lifted, dir * reach);
        if (ahead.feet - lifted).length() < reach * 0.9 {
            return;
        }
        let down = physics.move_swimmer(
            body.capsule,
            ahead.feet,
            DVec3::NEG_Y * (swims.exit + swims.float),
        );
        if !down.grounded || down.feet.y <= body.feet.y {
            return;
        }
        self.walker.body.feet = down.feet;
        self.walker.body.grounded = true;
        self.walker.body.fall = 0.0;
        self.velocity = DVec3::ZERO;
        self.mode = WaterMode::Walking;
    }

    /// Picks the mode for the depth the feet are at now, with hysteresis,
    /// carrying the velocity across between walking and floating.
    fn settle(&mut self, water: &Water, before: DVec3, swims: &Swims) {
        let body = &mut self.walker.body;
        let depth = water.depth_at(body.feet);
        let next = match self.mode {
            WaterMode::Walking | WaterMode::Wading => {
                if depth > swims.swim {
                    WaterMode::Swimming
                } else if depth > swims.wade
                    || (self.mode == WaterMode::Wading && depth >= swims.wade - swims.band)
                {
                    WaterMode::Wading
                } else {
                    WaterMode::Walking
                }
            }
            WaterMode::Swimming | WaterMode::Diving => {
                if depth <= 0.0 {
                    WaterMode::Walking
                } else if body.grounded && depth < swims.swim - swims.band {
                    if depth > swims.wade {
                        WaterMode::Wading
                    } else {
                        WaterMode::Walking
                    }
                } else if self.mode == WaterMode::Diving
                    && depth < swims.float - swims.band
                    && self.velocity.y > 0.0
                {
                    WaterMode::Swimming
                } else {
                    self.mode
                }
            }
        };
        let was_floating = matches!(self.mode, WaterMode::Swimming | WaterMode::Diving);
        let floating = matches!(next, WaterMode::Swimming | WaterMode::Diving);
        if floating && !was_floating {
            self.walker.airborne = None;
            self.walker.coyote = 0;
            let went = (body.feet - before) / TICK_DT;
            self.velocity = DVec3::new(went.x, body.fall, went.z);
        } else if was_floating && !floating {
            body.fall = if body.grounded { 0.0 } else { self.velocity.y };
            self.velocity = DVec3::ZERO;
        }
        self.mode = next;
    }

    /// Drains breath while the eyes are under water and refills it while
    /// they are out; with none left under water, owes
    /// [`Swims::drown_damage`] every [`Swims::drown_every`] ticks.
    fn breathe(&mut self, water: &Water, swims: &Swims) {
        let w = &self.walker;
        let eyes = w.body.feet + DVec3::Y * w.rig.first.eye_height;
        self.head_under = water.depth_at(eyes) > 0.0;
        if self.head_under {
            self.breath = (self.breath - TICK_DT).max(0.0);
        } else {
            self.breath = (self.breath + swims.refill * TICK_DT).min(swims.breath);
        }
        if self.head_under && self.breath <= 0.0 {
            self.drowning += 1;
            if self.drowning.is_multiple_of(swims.drown_every.max(1)) {
                self.owed += swims.drown_damage;
            }
        } else {
            self.drowning = 0;
        }
    }

    /// Pushes the drowning damage owed since the last call to `target`, with
    /// no source. Call it once a tick after [`Swimmer::step`], before
    /// [`Damages::apply`].
    pub fn drown(&mut self, target: EntityKey, damages: &mut Damages) {
        if self.owed > 0 {
            damages.push(target, None, self.owed);
            self.owed = 0;
        }
    }
}

/// The direction the walk keys ask for along `forward` and `right`, not normalized.
fn keys(stride: &Stride, forward: DVec3, right: DVec3) -> DVec3 {
    let mut dir = DVec3::ZERO;
    for (held, d) in [
        (stride.forward, forward),
        (stride.back, -forward),
        (stride.right, right),
        (stride.left, -right),
    ] {
        if held {
            dir += d;
        }
    }
    dir
}

/// Whether a horizontal move of `wanted` got less than half way (`went`).
fn stalled(wanted: DVec3, went: DVec3) -> bool {
    let want = DVec3::new(wanted.x, 0.0, wanted.z).length();
    let got = DVec3::new(went.x, 0.0, went.z).length();
    want > 1e-6 && got < want * 0.5
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use glam::{DQuat, DVec2};
    use oxel_core::{Area, Pool, River, WaterBody};

    use super::*;
    use crate::Capsule;

    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };

    fn lake(surface: f64, min_z: f64, max_z: f64) -> Water {
        Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface,
                area: Area::Rect {
                    min: DVec2::new(-5.0, min_z),
                    max: DVec2::new(5.0, max_z),
                },
            })],
        }
    }

    #[test]
    fn jumping_is_ignored_while_swimming_and_diving() {
        let water = lake(5.0, -20.0, 20.0);
        for mode in [WaterMode::Swimming, WaterMode::Diving] {
            let mut a = Swimmer::new(
                Walker::new(BODY, DVec3::Y * 2.0, 0.0, 0.0, 100.0),
                &Swims::default(),
            );
            a.mode = mode;
            let mut b = a;
            let mut p = Physics::new();
            for _ in 0..20 {
                a.step(
                    &mut p,
                    &water,
                    &Stroke {
                        stride: Stride {
                            jump_pressed: true,
                            jump_held: true,
                            ..Stride::default()
                        },
                        ..Stroke::default()
                    },
                    &Gaits::default(),
                    &Swims::default(),
                    0.1,
                );
                b.step(
                    &mut p,
                    &water,
                    &Stroke::default(),
                    &Gaits::default(),
                    &Swims::default(),
                    0.1,
                );
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn entering_water_clears_the_edge_jump_window() {
        let water = lake(5.0, -20.0, 20.0);
        let mut swimmer = Swimmer::new(
            Walker::new(BODY, DVec3::Y * 2.0, 0.0, 0.0, 100.0),
            &Swims::default(),
        );
        swimmer.walker.coyote = crate::jump::COYOTE_TICKS;
        swimmer.step(
            &mut Physics::new(),
            &water,
            &Stroke::default(),
            &Gaits::default(),
            &Swims::default(),
            0.1,
        );
        assert!(matches!(
            swimmer.mode,
            WaterMode::Swimming | WaterMode::Diving
        ));
        assert_eq!(swimmer.walker.coyote, 0);
    }

    /// Land at y = 0 for z in 0..10, a beach sloping down to y = -3 at
    /// z = -15, then a flat bottom to z = -40, under a lake whose surface is
    /// at y = 0 over z < 0.
    fn shore() -> (Physics, Water) {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.5, 5.0),
            DQuat::IDENTITY,
            DVec3::new(5.0, 0.5, 5.0),
        );
        let mut wedge = Vec::new();
        for x in [-5.0, 5.0] {
            for top in [DVec3::new(x, 0.0, 0.0), DVec3::new(x, -3.0, -15.0)] {
                wedge.push(top);
                wedge.push(DVec3::new(x, -4.0, top.z));
            }
        }
        p.add_hull(DVec3::ZERO, DQuat::IDENTITY, &wedge)
            .expect("a solid wedge");
        p.add_box(
            DVec3::new(0.0, -3.5, -27.5),
            DQuat::IDENTITY,
            DVec3::new(5.0, 0.5, 12.5),
        );
        (p, lake(0.0, -40.0, 0.0))
    }

    fn forward(walk_held: bool) -> Stroke {
        Stroke {
            stride: Stride {
                forward: true,
                walk_held,
                ..Stride::default()
            },
            ..Stroke::default()
        }
    }

    fn step(s: &mut Swimmer, p: &mut Physics, w: &Water, stroke: &Stroke) -> CameraState {
        s.step(p, w, stroke, &Gaits::default(), &Swims::default(), 0.1)
    }

    /// Steps until `done` or `limit` ticks, returning the modes seen in
    /// order, each once per run of ticks.
    fn modes_until(
        s: &mut Swimmer,
        p: &mut Physics,
        w: &Water,
        stroke: &Stroke,
        limit: u32,
        mut done: impl FnMut(&Swimmer) -> bool,
    ) -> Vec<WaterMode> {
        let mut seen = vec![s.mode];
        for _ in 0..limit {
            step(s, p, w, stroke);
            if seen.last() != Some(&s.mode) {
                seen.push(s.mode);
            }
            if done(s) {
                return seen;
            }
        }
        panic!(
            "not done after {limit} ticks: {seen:?} at {}",
            s.walker.body.feet
        );
    }

    fn eyes(s: &Swimmer) -> DVec3 {
        s.walker.body.feet + DVec3::Y * s.walker.rig.first.eye_height
    }

    #[test]
    fn walks_into_a_lake_swims_dives_surfaces_and_walks_back_out() {
        let (mut p, w) = shore();
        let walker = Walker::new(BODY, DVec3::new(0.0, 0.0, 5.0), 0.0, 0.0, 100.0);
        let mut s = Swimmer::new(walker, &Swims::default());
        let swims = Swims::default();

        // In: walking, wading, then swimming, each once.
        let mut wade_depths = Vec::new();
        let seen = modes_until(&mut s, &mut p, &w, &forward(false), 1200, |s| {
            if s.mode == WaterMode::Wading {
                wade_depths.push(w.depth_at(s.walker.body.feet));
            }
            // The head stays out from the first swimming tick, stroking.
            if s.mode == WaterMode::Swimming {
                assert!(!s.head_under, "eyes under at {}", s.walker.body.feet);
            }
            s.walker.body.feet.z < -25.0
        });
        assert_eq!(
            seen,
            [WaterMode::Walking, WaterMode::Wading, WaterMode::Swimming]
        );
        // Wading starts about knee deep and is slowed.
        assert!(wade_depths[0] > swims.wade && wade_depths[0] < swims.wade + 0.05);
        // Floating with the head out, over 3 m of water, never touching the bottom.
        for _ in 0..180 {
            step(&mut s, &mut p, &w, &Stroke::default());
            assert_eq!(s.mode, WaterMode::Swimming);
            assert!(w.depth_at(eyes(&s)) == 0.0, "eyes under: {}", eyes(&s));
            assert!(!s.head_under);
        }
        let depth = w.depth_at(s.walker.body.feet);
        assert!((depth - swims.float).abs() < 0.01, "floats at {depth}");

        // A dive goes under, and descending takes it deeper.
        let dive = Stroke {
            dive: true,
            ..Stroke::default()
        };
        step(&mut s, &mut p, &w, &dive);
        assert_eq!(s.mode, WaterMode::Diving);
        let down = Stroke {
            descend: true,
            ..Stroke::default()
        };
        for _ in 0..60 {
            let camera = step(&mut s, &mut p, &w, &down);
            assert_eq!(s.mode, WaterMode::Diving);
            // The first-person camera still sits at the eyes under water.
            assert_eq!(camera.pos, eyes(&s));
        }
        assert!(s.head_under);
        assert!(w.depth_at(eyes(&s)) > 0.5, "{}", eyes(&s));

        // Ascending comes back up to swimming at the surface.
        let up = Stroke {
            ascend: true,
            ..Stroke::default()
        };
        let seen = modes_until(&mut s, &mut p, &w, &up, 600, |s| {
            s.mode == WaterMode::Swimming
        });
        assert_eq!(seen, [WaterMode::Diving, WaterMode::Swimming]);
        for _ in 0..120 {
            step(&mut s, &mut p, &w, &Stroke::default());
            assert_eq!(s.mode, WaterMode::Swimming, "settles without flicker");
        }
        assert!(!s.head_under);

        // Turn round and swim back: wading, then walking up the beach.
        let about = Stroke {
            stride: Stride {
                look: [PI, 0.0],
                ..Stride::default()
            },
            ..Stroke::default()
        };
        step(&mut s, &mut p, &w, &about);
        let seen = modes_until(&mut s, &mut p, &w, &forward(false), 1200, |s| {
            s.walker.body.feet.z > 2.0
        });
        assert_eq!(
            seen,
            [WaterMode::Swimming, WaterMode::Wading, WaterMode::Walking]
        );
        assert!(s.walker.body.grounded && s.walker.body.feet.y.abs() < 0.05);
        assert_eq!(s.velocity, DVec3::ZERO);
    }

    #[test]
    fn wading_slows_the_gait() {
        // Knee-to-waist water over a flat floor.
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(50.0, 0.1, 50.0),
        );
        let w = lake(0.8, -50.0, 50.0);
        let walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let mut s = Swimmer::new(walker, &Swims::default());
        step(&mut s, &mut p, &w, &Stroke::default());
        assert_eq!(s.mode, WaterMode::Wading);
        let start = s.walker.body.feet;
        for _ in 0..60 {
            step(&mut s, &mut p, &w, &forward(false));
        }
        let went = (s.walker.body.feet - start).length();
        let want = Gaits::default().run * Swims::default().wade_scale;
        assert!((went - want).abs() < 0.01, "{went}");
    }

    #[test]
    fn modes_change_with_hysteresis() {
        let swims = Swims::default();
        let w = lake(0.0, -50.0, 50.0);
        let walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let mut s = Swimmer::new(walker, &swims);
        use WaterMode::{Swimming, Wading, Walking};
        // (depth of the feet, standing on the bottom, mode after)
        let cases = [
            (0.3, true, Walking),
            (0.55, true, Wading),
            (0.45, true, Wading),
            (0.55, true, Wading),
            (0.42, true, Wading),
            (0.38, true, Walking),
            (0.45, true, Walking),
            (0.52, true, Wading),
            (1.3, true, Swimming),
            // Floating bobs around 1.45; standing on the bottom it stays
            // swimming until clearly shallower than swimming depth.
            (1.2, true, Swimming),
            (1.2, false, Swimming),
            (1.16, true, Swimming),
            (1.14, true, Wading),
            (1.2, true, Wading),
            (1.26, true, Swimming),
            (1.0, false, Swimming),
            (0.45, true, Walking),
        ];
        for (n, (depth, grounded, want)) in cases.into_iter().enumerate() {
            let before = s.walker.body.feet;
            s.walker.body.feet = DVec3::new(0.0, -depth, 0.0);
            s.walker.body.grounded = grounded;
            s.settle(&w, before, &swims);
            assert_eq!(s.mode, want, "case {n}: depth {depth}");
        }
    }

    #[test]
    fn a_diver_leaves_for_the_surface_only_rising_and_clearly_above_floating_depth() {
        let swims = Swims::default();
        let w = lake(0.0, -50.0, 50.0);
        let walker = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let mut s = Swimmer::new(walker, &swims);
        use WaterMode::{Diving, Swimming};
        // (depth, vertical speed, mode after), each from diving.
        let cases = [
            (1.4, 0.5, Diving),
            (1.3, -0.5, Diving),
            (1.3, 0.0, Diving),
            (1.3, 0.5, Swimming),
            (3.0, 0.5, Diving),
        ];
        for (depth, vy, want) in cases {
            s.mode = Diving;
            s.velocity = DVec3::new(0.0, vy, 0.0);
            s.walker.body.feet = DVec3::new(0.0, -depth, 0.0);
            s.walker.body.grounded = false;
            s.settle(&w, s.walker.body.feet, &swims);
            assert_eq!(s.mode, want, "depth {depth}, rising {vy}");
        }
    }

    /// Open water 10 m deep: a flat floor at y = -10 under `water`.
    fn deep(water: Water) -> (Physics, Water) {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -10.5, 0.0),
            DQuat::IDENTITY,
            DVec3::new(100.0, 0.5, 100.0),
        );
        (p, water)
    }

    /// A swimmer floating at the surface (y = 0) at the origin, facing -Z.
    fn afloat(p: &mut Physics, w: &Water, pitch: f64) -> Swimmer {
        let swims = Swims::default();
        let feet = DVec3::new(0.0, -swims.float, 0.0);
        let mut s = Swimmer::new(Walker::new(BODY, feet, 0.0, pitch, 100.0), &swims);
        for _ in 0..120 {
            step(&mut s, p, w, &Stroke::default());
        }
        assert_eq!(s.mode, WaterMode::Swimming);
        s
    }

    #[test]
    fn a_river_carries_a_swimmer_downstream_at_its_speed_less_the_stroke() {
        // Flowing along +z at 1.5 m/s; the swimmer faces upstream (-z).
        let river = Water {
            bodies: vec![WaterBody::River(River {
                from: DVec3::new(0.0, 0.0, -100.0),
                to: DVec3::new(0.0, 0.0, 100.0),
                half_width: 20.0,
                speed: 1.5,
            })],
        };
        let sprint = Stroke {
            stride: Stride {
                forward: true,
                sprint_held: true,
                ..Stride::default()
            },
            ..Stroke::default()
        };
        let swims = Swims::default();
        // By hand: drift = current - stroke speed, in m/s along +z.
        let cases = [
            ("holding still", Stroke::default(), 1.5),
            ("slow stroke", forward(true), 1.5 - swims.slow),
            ("stroke", forward(false), 1.5 - swims.stroke),
            ("sprint", sprint, 1.5 - swims.fast),
        ];
        for (name, stroke, drift) in cases {
            let (mut p, w) = deep(river.clone());
            let mut s = afloat(&mut p, &w, 0.0);
            // Five seconds for drag to bring the stroke up to speed.
            for _ in 0..300 {
                step(&mut s, &mut p, &w, &stroke);
            }
            let start = s.walker.body.feet;
            for _ in 0..60 {
                step(&mut s, &mut p, &w, &stroke);
                assert_eq!(s.mode, WaterMode::Swimming, "{name}");
            }
            let went = s.walker.body.feet - start;
            assert!((went.z - drift).abs() < 1e-6, "{name}: {went}");
            assert!(went.x.abs() < 1e-9 && went.y.abs() < 1e-6, "{name}: {went}");
        }
    }

    #[test]
    fn looking_down_and_swimming_forward_dives_along_the_look() {
        let (mut p, w) = deep(lake(0.0, -100.0, 100.0));
        let pitch = -0.8;
        let mut s = afloat(&mut p, &w, pitch);
        step(&mut s, &mut p, &w, &forward(false));
        assert_eq!(s.mode, WaterMode::Diving);
        for _ in 0..240 {
            step(&mut s, &mut p, &w, &forward(false));
        }
        let start = s.walker.body.feet;
        for _ in 0..30 {
            step(&mut s, &mut p, &w, &forward(false));
        }
        let dir = (s.walker.body.feet - start).normalize();
        let look = DVec3::new(0.0, libm::sin(pitch), -libm::cos(pitch));
        assert!((dir - look).length() < 1e-6, "{dir}");
        let speed = (s.walker.body.feet - start).length() * 2.0;
        assert!((speed - Swims::default().stroke).abs() < 1e-6, "{speed}");
        // Looking level, forward swims along the surface instead.
        let mut level = afloat(&mut p, &w, 0.0);
        step(&mut level, &mut p, &w, &forward(false));
        assert_eq!(level.mode, WaterMode::Swimming);
    }

    #[test]
    fn an_idle_diver_sinks_slowly() {
        let (mut p, w) = deep(lake(0.0, -100.0, 100.0));
        let mut s = afloat(&mut p, &w, 0.0);
        let dive = Stroke {
            dive: true,
            ..Stroke::default()
        };
        step(&mut s, &mut p, &w, &dive);
        for _ in 0..300 {
            step(&mut s, &mut p, &w, &Stroke::default());
            assert_eq!(s.mode, WaterMode::Diving);
        }
        let sink = Swims::default().sink;
        assert!((s.velocity.y + sink).abs() < 1e-6, "{}", s.velocity);
        assert!((s.speed - sink).abs() < 1e-6);
    }

    #[test]
    fn swimmers_climb_out_onto_low_ledges_only() {
        // A pool 5 m deep over z < 0, with a ledge at z > 0 whose top is
        // `top` (the surface is at y = 0). The swimmer swims toward +z.
        let cases = [
            ("a step under water", -0.3, true),
            ("a low quay", 0.2, true),
            ("just low enough", 0.33, true),
            ("too high", 0.6, false),
        ];
        for (name, top, climbs) in cases {
            let (mut p, w) = deep(lake(0.0, -100.0, 0.0));
            p.add_box(
                DVec3::new(0.0, (top - 10.0) / 2.0, 50.0),
                DQuat::IDENTITY,
                DVec3::new(100.0, (top + 10.0) / 2.0, 50.0),
            );
            let swims = Swims::default();
            let feet = DVec3::new(0.0, -swims.float, -3.0);
            let mut s = Swimmer::new(Walker::new(BODY, feet, PI, 0.0, 100.0), &swims);
            for _ in 0..600 {
                step(&mut s, &mut p, &w, &forward(false));
            }
            let f = s.walker.body.feet;
            if climbs {
                assert_eq!(s.mode, WaterMode::Walking, "{name}: {f}");
                assert!(f.z > 0.3 && (f.y - top).abs() < 0.05, "{name}: {f}");
            } else {
                assert_eq!(s.mode, WaterMode::Swimming, "{name}: {f}");
                assert!(f.z < 0.0, "{name}: {f}");
            }
        }
    }

    #[test]
    fn breath_drains_under_water_refills_out_of_it_then_drowning_is_owed() {
        let (mut p, w) = deep(lake(0.0, -100.0, 100.0));
        let swims = Swims {
            breath: 2.0,
            refill: 4.0,
            drown_every: 30,
            drown_damage: 7,
            ..Swims::default()
        };
        let feet = DVec3::new(0.0, -swims.float, 0.0);
        let mut s = Swimmer::new(Walker::new(BODY, feet, 0.0, 0.0, 100.0), &swims);
        let mut go = |s: &mut Swimmer, stroke: &Stroke| {
            s.step(&mut p, &w, stroke, &Gaits::default(), &swims, 0.1);
        };
        let down = Stroke {
            dive: true,
            descend: true,
            ..Stroke::default()
        };
        // Diving: the eyes go under within a few ticks, then breath drains a tick's worth a tick.
        let mut ticks = 0;
        while !s.head_under {
            go(&mut s, &down);
            ticks += 1;
            assert!(ticks < 30);
        }
        let first = s.breath;
        assert!((first - (2.0 - TICK_DT)).abs() < 1e-12, "{first}");
        let mut empty_at = None;
        for n in 1..=200 {
            go(&mut s, &down);
            if s.breath == 0.0 && empty_at.is_none() {
                empty_at = Some(n);
            }
        }
        // 2 s is 120 ticks, the first already spent.
        let empty_at = empty_at.expect("breath runs out");
        assert!((118..=120).contains(&empty_at), "{empty_at}");
        // Drowning owes 7 every 30 ticks with no breath.
        let drowned = 200 - empty_at + 1;
        assert_eq!(s.drowning, drowned);
        assert_eq!(s.owed, 7 * (drowned / 30));
        let mut damages = Damages::new();
        s.drown(EntityKey(3), &mut damages);
        assert_eq!(s.owed, 0);
        assert_eq!(damages.pending().len(), 1);
        assert_eq!(damages.pending()[0].amount, 7 * (drowned / 30));
        s.drown(EntityKey(3), &mut damages);
        assert_eq!(damages.pending().len(), 1, "nothing more owed");
        // Surfacing stops the drowning and refills 4 s a second up to full.
        let up = Stroke {
            ascend: true,
            ..Stroke::default()
        };
        // Drowning goes on until the eyes are out.
        let mut rising = 0;
        while s.head_under {
            go(&mut s, &up);
            rising += 1;
        }
        assert_eq!(s.drowning, 0);
        let under = drowned + rising - 1;
        assert_eq!(
            s.owed,
            7 * (under / 30 - drowned / 30),
            "owed on the way up"
        );
        s.drown(EntityKey(3), &mut damages);
        let start = s.breath;
        go(&mut s, &Stroke::default());
        assert!((s.breath - (start + 4.0 * TICK_DT)).abs() < 1e-12);
        for _ in 0..60 {
            go(&mut s, &Stroke::default());
        }
        assert_eq!(s.breath, 2.0);
        assert_eq!(s.owed, 0);
    }

    #[test]
    fn out_of_water_a_swimmer_walks_exactly_as_a_walker() {
        let mut p1 = Physics::new();
        p1.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        let mut p2 = Physics::new();
        p2.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        // Water far away changes nothing.
        let w = lake(0.0, 30.0, 40.0);
        let start = Walker::new(BODY, DVec3::new(0.1, 0.4, 0.0), 0.2, 0.0, 90.0);
        let mut walker = start;
        let mut s = Swimmer::new(start, &Swims::default());
        for n in 0u32..300 {
            let stride = Stride {
                look: [0.01 * f64::from(n % 5) - 0.02, 0.0],
                toggle: n == 100,
                forward: n % 60 < 45,
                right: n % 80 > 60,
                sprint_held: (150..200).contains(&n),
                walk_held: n > 250,
                ..Stride::default()
            };
            let a = walker.step(&mut p1, &stride, &Gaits::default(), 0.1);
            let stroke = Stroke {
                stride,
                ..Stroke::default()
            };
            let b = step(&mut s, &mut p2, &w, &stroke);
            assert_eq!(a, b, "tick {n}");
            assert_eq!(walker, s.walker, "tick {n}");
            assert_eq!(s.mode, WaterMode::Walking);
        }
    }
}
