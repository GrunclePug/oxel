//! A walking player (SPEC 5.13): movement relative to the camera, the body's
//! heading in each mode, and the camera rig placed against the physics world.

use glam::DVec3;
use oxel_core::{CameraMode, CameraState, PlayerRig, TICK_DT, libm, turn_toward};
use serde::{Deserialize, Serialize};

use crate::{Capsule, Character, Physics};

/// One tick of walking input, as a game reads it from its actions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stride {
    /// Look change in radians: (yaw, pitch); positive yaw turns left, positive pitch looks up.
    pub look: [f64; 2],
    /// Switch between first and third person.
    pub toggle: bool,
    /// Walk forward.
    pub forward: bool,
    /// Walk backward.
    pub back: bool,
    /// Step left.
    pub left: bool,
    /// Step right.
    pub right: bool,
    /// Sprint was pressed this tick; a press released within [`Gaits::tap`]
    /// ticks is a tap, which turns sprint on until movement stops.
    pub sprint_pressed: bool,
    /// Sprint is held: it sprints while held.
    pub sprint_held: bool,
    /// Walk is held: it walks instead of running or sprinting.
    pub walk_held: bool,
}

/// How a walker moves this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gait {
    /// No walk input.
    #[default]
    Idle,
    /// Walk held.
    Walk,
    /// The default gait.
    Run,
    /// Sprint on, with stamina to spend.
    Sprint,
}

/// A game's gait speeds and stamina rules; rates are per second and advance per tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gaits {
    /// Walking speed in m/s.
    pub walk: f64,
    /// Running speed in m/s.
    pub run: f64,
    /// Sprinting speed in m/s.
    pub sprint: f64,
    /// Full stamina; stamina runs from 0 to this.
    pub stamina: f64,
    /// Stamina spent per second of sprinting.
    pub drain: f64,
    /// Stamina regained per second of anything else.
    pub regen: f64,
    /// Stamina needed to sprint again after running out.
    pub restart: f64,
    /// The longest sprint press, in ticks, that counts as a tap.
    pub tap: u32,
}

impl Default for Gaits {
    /// Walk 1.6, run 3.5, sprint 6 m/s; stamina 100, draining 12.5/s (8 s
    /// from full), regenerating 8.33/s (12 s from empty), restarting at 70;
    /// a press of up to 15 ticks (0.25 s) is a tap.
    fn default() -> Self {
        Self {
            tap: 15,
            walk: 1.6,
            run: 3.5,
            sprint: 6.0,
            stamina: 100.0,
            drain: 12.5,
            regen: 8.33,
            restart: 70.0,
        }
    }
}

/// A capsule character, the camera rig that holds its look, its heading and its gait.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walker {
    /// The body.
    pub body: Character,
    /// The camera rig; its yaw and pitch are the look.
    pub rig: PlayerRig,
    /// The body's heading about +Y, in radians (0 faces -Z).
    pub facing: f64,
    /// The gait of the last step.
    pub gait: Gait,
    /// Stamina, from 0 to [`Gaits::stamina`].
    pub stamina: f64,
    /// Sprint turned on by a tap; it stays on until movement stops.
    pub sprint_on: bool,
    /// Ticks the sprint press has been held, while it is.
    pub sprint_hold: Option<u32>,
    /// Stamina ran out and hasn't yet regained [`Gaits::restart`].
    pub exhausted: bool,
}

impl Walker {
    /// A walker standing at `feet`, looking along `yaw` and `pitch` (radians),
    /// with `stamina` to start.
    pub fn new(capsule: Capsule, feet: DVec3, yaw: f64, pitch: f64, stamina: f64) -> Self {
        let mut rig = PlayerRig::default();
        rig.look(yaw, pitch);
        Self {
            body: Character::new(capsule, feet),
            rig,
            facing: yaw,
            gait: Gait::Idle,
            stamina,
            sprint_on: false,
            sprint_hold: None,
            exhausted: false,
        }
    }

    /// Times the sprint press and turns sprint on when it was a tap.
    fn time_tap(&mut self, stride: &Stride, gaits: &Gaits) {
        if stride.sprint_pressed {
            self.sprint_hold = Some(0);
        }
        self.sprint_hold = match (self.sprint_hold, stride.sprint_held) {
            (hold, true) => Some(hold.unwrap_or(0).saturating_add(1)),
            (Some(ticks), false) => {
                if ticks <= gaits.tap {
                    self.sprint_on = true;
                }
                None
            }
            (None, false) => None,
        };
    }

    /// Picks this tick's gait from the stride and the stamina, then spends or
    /// regains stamina, and returns the gait's speed in m/s.
    pub(crate) fn pace(&mut self, stride: &Stride, moving: bool, gaits: &Gaits) -> f64 {
        self.time_tap(stride, gaits);
        if !moving {
            self.sprint_on = false;
        }
        if self.exhausted && self.stamina >= gaits.restart {
            self.exhausted = false;
        }
        let wants = self.sprint_on || stride.sprint_held;
        self.gait = if !moving {
            Gait::Idle
        } else if stride.walk_held {
            Gait::Walk
        } else if wants && !self.exhausted {
            Gait::Sprint
        } else {
            Gait::Run
        };
        if self.gait == Gait::Sprint {
            self.stamina -= gaits.drain * TICK_DT;
            if self.stamina <= 0.0 {
                self.stamina = 0.0;
                self.exhausted = true;
            }
        } else {
            self.stamina = (self.stamina + gaits.regen * TICK_DT).min(gaits.stamina);
        }
        match self.gait {
            Gait::Idle => 0.0,
            Gait::Walk => gaits.walk,
            Gait::Run => gaits.run,
            Gait::Sprint => gaits.sprint,
        }
    }

    /// Steps one tick: turns the look, picks the gait and spends or regains
    /// stamina, walks at the gait's speed relative to the camera's yaw, turns
    /// the body (with the look in first person, toward the walk by at most
    /// `turn` radians in third person), and returns the camera.
    pub fn step(
        &mut self,
        physics: &mut Physics,
        stride: &Stride,
        gaits: &Gaits,
        turn: f64,
    ) -> CameraState {
        let wish = self.turn_look(stride);
        let speed = self.pace(stride, wish != DVec3::ZERO, gaits);
        self.body
            .step(physics, wish.normalize_or_zero() * speed * TICK_DT);
        self.finish(physics, wish, turn)
    }

    /// Applies the look and the toggle, and returns the walk direction the
    /// held keys ask for, relative to the new yaw: horizontal, not normalized.
    pub(crate) fn turn_look(&mut self, stride: &Stride) -> DVec3 {
        self.rig.look(stride.look[0], stride.look[1]);
        if stride.toggle {
            self.rig.toggle();
        }
        // Yaw 0 looks along -Z.
        let yaw = self.rig.yaw();
        let forward = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw));
        let right = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
        let mut wish = DVec3::ZERO;
        for (held, dir) in [
            (stride.forward, forward),
            (stride.back, -forward),
            (stride.right, right),
            (stride.left, -right),
        ] {
            if held {
                wish += dir;
            }
        }
        wish
    }

    /// Turns the body for the walk direction `wish` and updates the camera rig.
    pub(crate) fn finish(&mut self, physics: &mut Physics, wish: DVec3, turn: f64) -> CameraState {
        let yaw = self.rig.yaw();
        self.facing = match self.rig.mode() {
            CameraMode::FirstPerson => yaw,
            CameraMode::ThirdPerson if wish != DVec3::ZERO => {
                turn_toward(self.facing, libm::atan2(-wish.x, -wish.z), turn)
            }
            CameraMode::ThirdPerson => self.facing,
        };
        self.rig.update(self.body.feet, |from, to, r| {
            physics.sphere_cast(from, to, r)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_1_SQRT_2;

    use oxel_core::camera::BLEND_TICKS;

    use super::*;

    fn floor() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            glam::DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        p
    }

    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };

    /// Runs at 3 m/s, which the movement tests measure against.
    const RUN3: Gaits = Gaits {
        walk: 1.6,
        run: 3.0,
        sprint: 6.0,
        stamina: 100.0,
        drain: 12.5,
        regen: 8.33,
        restart: 70.0,
        tap: 15,
    };

    /// A floor wide enough to sprint across for minutes.
    fn wide_floor() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            glam::DQuat::IDENTITY,
            DVec3::new(5000.0, 0.1, 5000.0),
        );
        p
    }

    /// Forward, plus sprint pressed, sprint held and walk held as given.
    fn ahead(sprint_pressed: bool, sprint_held: bool, walk_held: bool) -> Stride {
        Stride {
            forward: true,
            sprint_pressed,
            sprint_held,
            walk_held,
            ..Stride::default()
        }
    }

    /// Steps `ticks` times with `stride` and returns each tick's gait.
    fn gaits(w: &mut Walker, p: &mut Physics, stride: &Stride, ticks: u32) -> Vec<Gait> {
        (0..ticks)
            .map(|_| {
                w.step(p, stride, &Gaits::default(), 0.1);
                w.gait
            })
            .collect()
    }

    fn fresh() -> Walker {
        Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, Gaits::default().stamina)
    }

    #[test]
    fn each_gait_moves_at_its_set_speed() {
        let run = ahead(false, false, false);
        let held = ahead(false, true, false);
        let cases = [
            (
                "idle",
                Stride::default(),
                Stride::default(),
                Gait::Idle,
                0.0,
            ),
            ("run", run, run, Gait::Run, 3.5),
            (
                "walk",
                ahead(false, false, true),
                ahead(false, false, true),
                Gait::Walk,
                1.6,
            ),
            (
                "sprint held",
                ahead(true, true, false),
                held,
                Gait::Sprint,
                6.0,
            ),
            (
                "walk over sprint",
                ahead(true, true, true),
                ahead(false, true, true),
                Gait::Walk,
                1.6,
            ),
            // Pressed and released within the first tick.
            ("tapped", ahead(true, false, false), run, Gait::Sprint, 6.0),
        ];
        for (name, first, rest, gait, speed) in cases {
            let mut p = wide_floor();
            let mut w = fresh();
            let seen = gaits(&mut w, &mut p, &first, 1);
            let seen = [seen, gaits(&mut w, &mut p, &rest, 59)].concat();
            assert!(seen.iter().all(|&g| g == gait), "{name}: {seen:?}");
            let flat = DVec3::new(w.body.feet.x, 0.0, w.body.feet.z);
            assert!(
                (flat.length() - speed).abs() < 0.05,
                "{name}: {}",
                w.body.feet
            );
        }
        // Other settings move at their own speeds.
        let mut p = wide_floor();
        let mut w = fresh();
        let slow = Gaits {
            sprint: 2.0,
            ..Gaits::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &ahead(false, true, false), &slow, 0.1);
        }
        assert!((-w.body.feet.z - 2.0).abs() < 0.05, "{}", w.body.feet);
    }

    #[test]
    fn holding_sprint_sprints_and_releasing_runs() {
        let tap = Gaits::default().tap;
        // Held for one tick past a tap, the press is a hold: releasing runs.
        // Held for exactly a tap, it keeps sprinting after the release.
        for (held_for, after) in [(tap + 1, Gait::Run), (tap, Gait::Sprint), (1, Gait::Sprint)] {
            let mut p = wide_floor();
            let mut w = fresh();
            let held = gaits(&mut w, &mut p, &ahead(true, true, false), 1);
            let rest = gaits(&mut w, &mut p, &ahead(false, true, false), held_for - 1);
            let held = [held, rest].concat();
            assert!(
                u32::try_from(held.len()) == Ok(held_for)
                    && held.iter().all(|&g| g == Gait::Sprint),
                "{held_for}: {held:?}"
            );
            assert_eq!(
                gaits(&mut w, &mut p, &ahead(false, false, false), 5),
                vec![after; 5],
                "held {held_for} ticks"
            );
        }
    }

    #[test]
    fn a_tap_sprints_until_movement_stops() {
        let mut p = wide_floor();
        let mut w = fresh();
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(true, true, false), 1),
            [Gait::Sprint]
        );
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, false), 120),
            vec![Gait::Sprint; 120]
        );
        // Walking holds the sprint back without turning it off.
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, true), 10),
            vec![Gait::Walk; 10]
        );
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, false), 10),
            vec![Gait::Sprint; 10]
        );
        // One tick without walk input turns it off.
        assert_eq!(gaits(&mut w, &mut p, &Stride::default(), 1), [Gait::Idle]);
        assert!(!w.sprint_on);
        assert_eq!(
            gaits(&mut w, &mut p, &ahead(false, false, false), 10),
            vec![Gait::Run; 10]
        );
        // Opposite keys that cancel are no movement either.
        gaits(&mut w, &mut p, &ahead(true, true, false), 1);
        let cancel = Stride {
            back: true,
            ..ahead(false, false, false)
        };
        assert_eq!(gaits(&mut w, &mut p, &cancel, 1), [Gait::Idle]);
        assert!(!w.sprint_on);
    }

    #[test]
    fn stamina_drains_while_sprinting_and_regenerates_otherwise() {
        let set = Gaits::default();
        let tick = |rate: f64| rate / 60.0;
        let cases = [
            ("sprint", ahead(false, true, false), -tick(set.drain)),
            ("run", ahead(false, false, false), tick(set.regen)),
            ("walk", ahead(false, true, true), tick(set.regen)),
            ("idle", Stride::default(), tick(set.regen)),
        ];
        for (name, stride, per_tick) in cases {
            let mut p = wide_floor();
            let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 50.0);
            for n in 1..=120 {
                w.step(&mut p, &stride, &set, 0.1);
                let want = 50.0 + per_tick * f64::from(n);
                assert!(
                    (w.stamina - want).abs() < 1e-9,
                    "{name} tick {n}: {}",
                    w.stamina
                );
            }
        }
        // Regeneration stops at full.
        let mut p = wide_floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 99.9);
        gaits(&mut w, &mut p, &Stride::default(), 60);
        assert_eq!(w.stamina, set.stamina);
    }

    /// Ticks until the gait first differs from the last tick's, at most `limit`.
    fn ticks_until_change(w: &mut Walker, p: &mut Physics, stride: &Stride, limit: u32) -> u32 {
        let from = w.gait;
        for n in 1..=limit {
            w.step(p, stride, &Gaits::default(), 0.1);
            if w.gait != from {
                return n;
            }
        }
        panic!("still {from:?} after {limit} ticks");
    }

    #[test]
    fn running_out_stops_sprinting_until_seventy_then_a_kept_sprint_resumes() {
        // A tap held on, and Shift held throughout: both resume by themselves.
        for (name, press, keep) in [
            (
                "tapped",
                ahead(true, false, false),
                ahead(false, false, false),
            ),
            ("held", ahead(true, true, false), ahead(false, true, false)),
        ] {
            let mut p = wide_floor();
            let mut w = fresh();
            gaits(&mut w, &mut p, &press, 1);
            // 100 at 12.5 a second is 8 s: 480 ticks, the press's included.
            let sprinted = ticks_until_change(&mut w, &mut p, &keep, 600);
            assert!((479..=481).contains(&sprinted), "{name}: {sprinted}");
            assert_eq!(w.gait, Gait::Run, "{name}");
            assert!(w.exhausted, "{name}");
            // The exhausting tick spent the last of it; this one regained a tick's worth.
            assert!(
                (w.stamina - 8.33 / 60.0).abs() < 1e-9,
                "{name}: {}",
                w.stamina
            );
            // 70 at 8.33 a second takes about 8.4 s.
            let ran = ticks_until_change(&mut w, &mut p, &keep, 1000);
            assert!((504..=506).contains(&ran), "{name}: {ran}");
            assert_eq!(w.gait, Gait::Sprint, "{name}");
            assert!(!w.exhausted, "{name}");
        }
    }

    #[test]
    fn sprint_cannot_restart_below_seventy() {
        let mut p = wide_floor();
        let mut w = fresh();
        gaits(&mut w, &mut p, &ahead(true, false, false), 1);
        ticks_until_change(&mut w, &mut p, &ahead(false, false, false), 600);
        assert!(w.exhausted);
        // Stopping turns sprint off; pressing and holding it again below 70 runs.
        gaits(&mut w, &mut p, &Stride::default(), 1);
        while w.stamina < 69.0 {
            let seen = gaits(&mut w, &mut p, &ahead(true, true, false), 1);
            assert_eq!(seen, [Gait::Run], "at {}", w.stamina);
        }
        // Once back at 70 the held sprint starts.
        let seen = gaits(&mut w, &mut p, &ahead(false, true, false), 120);
        let first = seen
            .iter()
            .position(|&g| g == Gait::Sprint)
            .expect("sprints again");
        assert!(seen[first..].iter().all(|&g| g == Gait::Sprint), "{seen:?}");
        assert!(w.stamina < 70.0 && !w.exhausted);
    }

    /// A mixed walk over a ledge in both camera modes, as `{:?}` of the
    /// walker's state every 50 ticks.
    fn mixed_walk() -> Vec<String> {
        let mut p = floor();
        p.add_box(
            DVec3::new(0.0, 0.1, -4.0),
            glam::DQuat::IDENTITY,
            DVec3::new(3.0, 0.1, 1.0),
        );
        let mut w = Walker::new(BODY, DVec3::new(0.2, 0.5, 0.1), 0.3, -0.1, 80.0);
        let mut out = Vec::new();
        for n in 0u32..400 {
            let stride = Stride {
                look: [0.004 * f64::from(n % 7) - 0.01, 0.002],
                toggle: n == 120 || n == 300,
                forward: n % 90 < 70,
                back: false,
                left: n % 130 > 100,
                right: n % 170 < 20,
                sprint_pressed: n == 30 || n == 200,
                sprint_held: (200..260).contains(&n),
                walk_held: (330..360).contains(&n),
            };
            w.step(&mut p, &stride, &Gaits::default(), 0.1);
            if n % 50 == 49 {
                out.push(format!(
                    "{:?} {:?} {:?} {:?}",
                    w.body, w.facing, w.gait, w.stamina
                ));
            }
        }
        out
    }

    /// Recorded from `Walker::step` before swimming was added: games that
    /// never enter water must keep moving exactly as they did. The floating
    /// origin (`Physics::with_floating_origin`) is off here, as in every
    /// world made with `Physics::new`, so these stay as they were too.
    #[test]
    fn walking_matches_the_recorded_walk_exactly() {
        let body = |x: &str, y: &str, z: &str| {
            format!(
                "Character {{ capsule: Capsule {{ radius: 0.3, height: 1.8 }}, \
                 feet: DVec3({x}, {y}, {z}), fall: 0.0, grounded: true }}"
            )
        };
        let want = [
            (
                body(
                    "-0.16690830123011513",
                    "0.2199999999999996",
                    "-3.301707754471775",
                ),
                "0.38800000000000007 Sprint 79.99833333333356",
            ),
            (
                body(
                    "-1.222080351216781",
                    "0.019999999999996864",
                    "-5.658150110227038",
                ),
                "0.48000000000000015 Run 79.99666666666712",
            ),
            (
                body(
                    "-3.504161803433618",
                    "0.019999999999999584",
                    "-7.145575165681091",
                ),
                "0.5760000000000002 Run 86.93833333333401",
            ),
            (
                body(
                    "-3.649565997848541",
                    "0.020099999999997516",
                    "-9.008621193076937",
                ),
                "0.6760000000000003 Run 93.8800000000009",
            ),
            (
                body(
                    "-7.584575305033749",
                    "0.019999999999984634",
                    "-11.384722196849312",
                ),
                "1.5653981633974485 Sprint 83.46333333333448",
            ),
            (
                body(
                    "-9.603390093181822",
                    "0.019999999999104862",
                    "-11.817408432541944",
                ),
                "0.8880000000000005 Run 86.9333333333347",
            ),
            (
                body(
                    "-11.058907491680888",
                    "0.01999999999999774",
                    "-13.258821880035493",
                ),
                "1.0000000000000004 Walk 93.87500000000159",
            ),
            (
                body(
                    "-13.11492378377313",
                    "0.01999999702962032",
                    "-13.371022705007876",
                ),
                "1.0880000000000005 Run 100.0",
            ),
        ]
        .map(|(b, rest)| format!("{b} {rest}"));
        assert_eq!(mixed_walk(), want);
    }

    #[test]
    fn walks_relative_to_the_look_and_faces_it_in_first_person() {
        let mut p = floor();
        // Looking a quarter turn left: forward is -X.
        let mut w = Walker::new(BODY, DVec3::ZERO, std::f64::consts::FRAC_PI_2, 0.0, 100.0);
        let walk = Stride {
            forward: true,
            ..Stride::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &walk, &RUN3, 0.1);
        }
        assert!((w.body.feet.x + 3.0).abs() < 0.05, "{}", w.body.feet);
        assert!(w.body.feet.z.abs() < 0.01, "{}", w.body.feet);
        assert_eq!(w.facing, w.rig.yaw());
    }

    #[test]
    fn third_person_turns_the_body_toward_the_walk_at_a_capped_rate() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let toggle = Stride {
            toggle: true,
            ..Stride::default()
        };
        w.step(&mut p, &toggle, &RUN3, 0.1);
        // Step right: the body should turn toward -pi/2, 0.1 rad a tick.
        let right = Stride {
            right: true,
            ..Stride::default()
        };
        w.step(&mut p, &right, &RUN3, 0.1);
        assert!((w.facing + 0.1).abs() < 1e-12, "{}", w.facing);
        for _ in 0..30 {
            w.step(&mut p, &right, &RUN3, 0.1);
        }
        assert!(
            (w.facing + std::f64::consts::FRAC_PI_2).abs() < 1e-9,
            "{}",
            w.facing
        );
        // Standing still keeps the heading.
        w.step(&mut p, &Stride::default(), &RUN3, 0.1);
        assert!((w.facing + std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(w.rig.yaw(), 0.0, "the look stays where it was");
    }

    #[test]
    fn opposite_keys_cancel() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.3, 0.0, 100.0);
        let both = Stride {
            forward: true,
            back: true,
            left: true,
            right: true,
            ..Stride::default()
        };
        for _ in 0..30 {
            w.step(&mut p, &both, &RUN3, 0.1);
        }
        assert!(
            w.body.feet.x.abs() < 1e-9 && w.body.feet.z.abs() < 1e-9,
            "{}",
            w.body.feet
        );
    }

    #[test]
    fn diagonal_walking_keeps_the_speed() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let diagonal = Stride {
            forward: true,
            right: true,
            ..Stride::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &diagonal, &RUN3, 0.1);
        }
        let flat = DVec3::new(w.body.feet.x, 0.0, w.body.feet.z);
        assert!((flat.length() - 3.0).abs() < 0.05, "{}", w.body.feet);
        assert!((w.body.feet.x - flat.length() * FRAC_1_SQRT_2).abs() < 1e-9);
        assert!((w.body.feet.z + flat.length() * FRAC_1_SQRT_2).abs() < 1e-9);
    }

    #[test]
    fn first_person_puts_the_camera_at_the_eyes() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::new(1.0, 0.0, 2.0), 0.4, -0.2, 100.0);
        let camera = w.step(&mut p, &Stride::default(), &RUN3, 0.1);
        assert_eq!(camera.pos, w.body.feet + DVec3::Y * w.rig.first.eye_height);
        assert_eq!((camera.yaw, camera.pitch), (0.4, -0.2));
    }

    #[test]
    fn the_boom_stops_short_of_a_wall_behind() {
        // Looking along -Z, the third-person camera swings out behind, to +Z.
        let toggle = Stride {
            toggle: true,
            ..Stride::default()
        };
        let mut ends = Vec::new();
        for wall in [false, true] {
            let mut p = floor();
            if wall {
                // Its near face is 1 m behind the feet.
                p.add_box(
                    DVec3::new(0.0, 1.5, 1.2),
                    glam::DQuat::IDENTITY,
                    DVec3::new(5.0, 1.5, 0.2),
                );
            }
            let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            let mut camera = w.step(&mut p, &toggle, &RUN3, 0.1);
            for _ in 0..15 {
                camera = w.step(&mut p, &Stride::default(), &RUN3, 0.1);
            }
            ends.push(camera.pos.z);
        }
        let radius = PlayerRig::default().third.radius;
        assert!(
            ends[0] > 2.5,
            "an open floor gives the full boom: {}",
            ends[0]
        );
        assert!(
            ends[1] > 0.0 && ends[1] <= 1.0 - radius + 1e-6,
            "the wall stops the boom: {}",
            ends[1]
        );
    }

    #[test]
    fn the_body_follows_the_mode_the_camera_shows() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        let step_right = |toggle| Stride {
            toggle,
            right: true,
            ..Stride::default()
        };
        // The toggle tick still faces the look: the mode changes inside the
        // camera update, after the body has turned.
        w.step(&mut p, &step_right(true), &RUN3, 0.1);
        assert_eq!(w.facing, 0.0);
        w.step(&mut p, &step_right(false), &RUN3, 0.1);
        assert!(
            (w.facing + 0.1).abs() < 1e-12,
            "third person turns: {}",
            w.facing
        );
        for _ in 0..BLEND_TICKS {
            w.step(&mut p, &step_right(false), &RUN3, 0.1);
        }
        // Back to first person: while the boom shrinks over the blend the
        // camera still shows third person, so the body keeps turning toward
        // the walk; once the camera is at the eyes, it faces the look.
        let before = w.facing;
        // The toggle tick is the first of the blend's ticks.
        w.step(&mut p, &step_right(true), &RUN3, 0.1);
        for tick in 1..BLEND_TICKS {
            assert_eq!(w.rig.mode(), CameraMode::ThirdPerson, "blend tick {tick}");
            w.step(&mut p, &step_right(false), &RUN3, 0.1);
        }
        assert!(
            w.facing < before,
            "kept turning toward the walk: {before} -> {}",
            w.facing
        );
        assert_eq!(w.rig.mode(), CameraMode::FirstPerson);
        w.step(&mut p, &step_right(false), &RUN3, 0.1);
        assert_eq!(w.facing, w.rig.yaw());
    }
}
