//! Fixed-tick jumping and capsule-checked ledge climbs.
use crate::{Capsule, HitFilter, Physics, Probe, Stride, Walker};
use oxel_core::{TICK_DT, glam::DVec3, libm};
use serde::{Deserialize, Serialize};

fn probe(c: Capsule) -> Probe {
    Probe::Capsule {
        a: DVec3::Y * c.radius,
        b: DVec3::Y * (c.height - c.radius),
        radius: c.radius,
    }
}

/// Ticks after walking off support during which a press may still jump.
pub const COYOTE_TICKS: u32 = 4;
/// Ticks a press waits for support before expiring.
pub const BUFFER_TICKS: u32 = 5;
/// Duration of an up-and-over ledge climb (0.6 seconds).
pub const CLIMB_TICKS: u32 = 36;

pub(crate) fn zero(value: &u32) -> bool {
    *value == 0
}

/// Per-walker jump parameters, in metres and seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Jump {
    /// Apex above take-off; 65 cm is a modest running human jump.
    pub height: f64,
    /// Downward acceleration, default terrestrial gravity.
    pub gravity: f64,
    /// Horizontal acceleration while airborne in m/s²; momentum is retained.
    pub air_control: f64,
}
impl Default for Jump {
    fn default() -> Self {
        Self {
            height: 0.65,
            gravity: 9.81,
            air_control: 3.0,
        }
    }
}
impl Jump {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Saved up-and-over path. The first half raises the capsule, the second
/// moves it over the lip; both legs use smoothstep easing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Climb {
    /// Starting feet in world coordinates.
    pub from: DVec3,
    /// Standing feet on the top, with controller clearance.
    pub to: DVec3,
    /// Completed ticks.
    pub tick: u32,
}
/// Optional movement history, created by a jump press or a fall over 15 cm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Airborne {
    /// Elapsed flight ticks, keeping take-off at least one complete crossfade.
    pub flight_ticks: u32,
    /// Remaining input buffer.
    pub buffer: u32,
    /// Horizontal velocity in m/s.
    pub velocity: DVec3,
    /// Highest feet elevation reached this flight.
    pub peak: f64,
    /// Whether this is a jump flight rather than a waiting input.
    pub flying: bool,
    /// Ticks of grounded landing animation remaining.
    pub landing: u32,
    /// Fall distance reported on landing, for the game to consume.
    pub fall_distance: Option<f64>,
    /// A scripted ledge climb, if active.
    pub climb: Option<Climb>,
}
impl Walker {
    /// True while a scripted climb owns movement and ignores input.
    pub fn is_climbing(&self) -> bool {
        self.airborne.is_some_and(|a| a.climb.is_some())
    }

    /// Chooses the movement clip, leaving gait selection to the caller.
    /// Jump landings and ordinary falls with an impact-speed distance above
    /// 0.15 m play eight ticks of `Landing`, regardless of jump history.
    /// Smaller ordinary contacts leave gait selection to the caller.
    pub fn movement_clip(&self) -> Option<MovementClip> {
        let a = self.airborne?;
        if a.climb.is_some() {
            Some(MovementClip::Climb)
        } else if a.landing > 0 {
            Some(MovementClip::Landing)
        } else if a.flying && !self.body.grounded {
            Some(if a.flight_ticks <= 8 {
                MovementClip::Takeoff
            } else if self.body.fall > 0.0 {
                MovementClip::Rising
            } else {
                MovementClip::Falling
            })
        } else {
            None
        }
    }

    /// Takes the most recent landing distance once, in metres.
    /// Jumps measure from the saved apex; ordinary falls use impact speed,
    /// quantized to one tick. Ordinary falls above 0.15 m store the distance
    /// and play eight landing ticks regardless of jump history. Smaller contacts
    /// expose their impact-speed estimate only until the next movement tick.
    pub fn take_fall_distance(&mut self) -> Option<f64> {
        if let Some(distance) = self.airborne.as_mut().and_then(|a| a.fall_distance.take()) {
            if self.body.grounded {
                self.body.fall = 0.0;
            }
            return Some(distance);
        }
        // Ordinary falls retain their impact velocity for one tick. This
        // estimate is quantized to the last tick; jumping tracks the apex.
        if self.body.grounded && self.body.fall < 0.0 {
            let distance = self.body.fall * self.body.fall / (2.0 * crate::GRAVITY);
            self.body.fall = 0.0;
            Some(distance)
        } else {
            None
        }
    }

    pub(crate) fn move_walker(&mut self, physics: &mut Physics, stride: &Stride, movement: DVec3) {
        if let Some(mut climb) = self.airborne.and_then(|a| a.climb) {
            climb.tick += 1;
            let t = f64::from(climb.tick) / f64::from(CLIMB_TICKS);
            let ease = |x: f64| {
                let x = x.clamp(0.0, 1.0);
                x * x * (3.0 - 2.0 * x)
            };
            let high = climb.from.with_y(climb.to.y);
            let displacement =
                (high - climb.from) * ease(t * 2.0) + (climb.to - high) * ease(t * 2.0 - 1.0);
            self.body.feet = climb.from + physics.feet_on_grid(displacement);
            self.body.fall = 0.0;
            self.body.grounded = climb.tick == CLIMB_TICKS;
            if let Some(a) = &mut self.airborne {
                a.climb = (climb.tick < CLIMB_TICKS).then_some(climb);
                a.landing = if self.body.grounded { 8 } else { 0 };
            }
            return;
        }
        let before = self.body.feet;
        let grounded = self.body.grounded;
        let coyote = self.coyote > 0;
        self.coyote = self.coyote.saturating_sub(1);
        if stride.jump_pressed || (stride.jump_held && grounded) {
            let a = self.airborne.get_or_insert(Airborne {
                flight_ticks: 0,
                buffer: 0,
                velocity: movement / TICK_DT,
                peak: before.y,
                flying: false,
                landing: 0,
                fall_distance: None,
                climb: None,
            });
            // A held button may climb, but never auto-bounces after landing.
            if stride.jump_pressed {
                a.buffer = BUFFER_TICKS;
            }
            if stride.jump_held
                && grounded
                && movement != DVec3::ZERO
                && let Some(to) = self.ledge(physics, movement.normalize())
            {
                if let Some(a) = &mut self.airborne {
                    a.climb = Some(Climb {
                        from: before,
                        to: before + physics.feet_on_grid(to - before),
                        tick: 0,
                    });
                    a.buffer = 0;
                }
                self.body.grounded = false;
                return;
            }
        }
        let mut a = self.airborne;
        if let Some(state) = &mut a {
            state.landing = state.landing.saturating_sub(1);
            if state.buffer > 0 && (grounded || (coyote && !state.flying)) {
                state.flying = true;
                self.coyote = 0;
                state.flight_ticks = 0;
                state.buffer = 0;
                state.landing = 0;
                state.peak = before.y;
                state.velocity = movement / TICK_DT;
                self.body.fall = libm::sqrt(2.0 * self.jump.gravity * self.jump.height);
                self.body.grounded = false;
            }
        }
        if let Some(state) = &mut a
            && state.flying
            && !self.body.grounded
        {
            state.flight_ticks = state.flight_ticks.saturating_add(1);
            let target = movement / TICK_DT;
            let change = target - state.velocity;
            let length = change.length();
            state.velocity +=
                change * (self.jump.air_control * TICK_DT / length.max(1e-12)).min(1.0);
            let dy = self.body.fall * TICK_DT - 0.5 * self.jump.gravity * TICK_DT * TICK_DT;
            let desired = state.velocity * TICK_DT + DVec3::Y * dy;
            let moved = physics.move_swimmer(self.body.capsule, before, desired);
            self.body.feet = moved.feet;
            self.body.fall -= self.jump.gravity * TICK_DT;
            self.body.grounded = moved.grounded && dy <= 0.0;
            if dy > 0.0 && moved.feet.y - before.y < dy - 0.001 {
                self.body.fall = 0.0;
            }
            state.peak = state.peak.max(moved.feet.y);
        } else {
            self.body.step(physics, movement);
        }
        let impact = self.body.fall * self.body.fall / (2.0 * crate::GRAVITY);
        let landed = !grounded && self.body.grounded;
        if landed && impact > 0.15 && a.is_none() {
            a = Some(Airborne {
                flight_ticks: 0,
                buffer: 0,
                velocity: DVec3::ZERO,
                peak: before.y,
                flying: false,
                landing: 0,
                fall_distance: None,
                climb: None,
            });
        }
        if let Some(state) = &mut a {
            if landed && (state.flying || impact > 0.15) {
                state.fall_distance = Some(if state.flying {
                    (state.peak - self.body.feet.y).max(0.0)
                } else {
                    self.body.fall * self.body.fall / (2.0 * crate::GRAVITY)
                });
                state.flying = false;
                state.landing = 8;
                if state.buffer > 0 {
                    self.body.fall = libm::sqrt(2.0 * self.jump.gravity * self.jump.height);
                    self.body.grounded = false;
                    state.flying = true;
                    state.flight_ticks = 0;
                    state.buffer = 0;
                    state.peak = self.body.feet.y;
                    state.landing = 0;
                    state.velocity = movement / TICK_DT;
                }
            }
            state.buffer = state.buffer.saturating_sub(1);
        }
        self.airborne = a;
        if grounded && !self.body.grounded && !self.airborne.is_some_and(|a| a.flying) {
            self.coyote = COYOTE_TICKS;
        }
        if self.body.grounded {
            self.coyote = 0;
        }
    }

    fn ledge(&self, physics: &mut Physics, direction: DVec3) -> Option<DVec3> {
        let capsule = self.body.capsule;
        let from = self.body.feet;
        let max = capsule.height * (1.1 / 1.7);
        let ahead = direction * (capsule.radius * 2.0 + 0.3);
        let wall = physics.shape_cast(
            probe(capsule),
            from,
            from + physics.feet_on_grid(direction * 0.3),
            HitFilter::WORLD,
        )?;
        if wall.normal.y.abs() > 0.2 {
            return None;
        }
        let high_offset = ahead + DVec3::Y * (max + 0.04);
        let high = from + physics.feet_on_grid(high_offset);
        let hit = physics.shape_cast(
            probe(capsule),
            high,
            from + physics.feet_on_grid(high_offset - DVec3::Y * max),
            HitFilter::WORLD,
        )?;
        let to_offset = high_offset - DVec3::Y * hit.distance + DVec3::Y * 0.02;
        let to = from + physics.feet_on_grid(to_offset);
        if hit.normal.y < 0.7 || to.y - from.y <= 0.15 || to.y - from.y > max + 0.001 {
            return None;
        }
        let corner = from + physics.feet_on_grid(DVec3::Y * to_offset.y);
        if physics.overlaps_capsule(capsule, to)
            || physics
                .shape_cast(
                    probe(capsule),
                    from + physics.feet_on_grid(DVec3::Y * 0.03),
                    corner,
                    HitFilter::WORLD,
                )
                .is_some()
            || physics
                .shape_cast(probe(capsule), corner, to, HitFilter::WORLD)
                .is_some()
        {
            return None;
        }
        Some(to)
    }
}

/// Shared movement phases for a game's animation IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovementClip {
    /// Initial extension after impulse.
    Takeoff,
    /// Upward flight near the apex.
    Rising,
    /// Downward flight.
    Falling,
    /// Grounded recovery.
    Landing,
    /// Pulling onto a ledge.
    Climb,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capsule, Gaits};
    use oxel_core::glam::DQuat;
    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.7,
    };
    fn setup(ledge: Option<(f64, bool)>) -> (Physics, Walker) {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        if let Some((h, roof)) = ledge {
            p.add_box(
                DVec3::new(0.0, h / 2.0, -1.0),
                DQuat::IDENTITY,
                DVec3::new(2.0, h / 2.0, 0.5),
            );
            if roof {
                p.add_box(
                    DVec3::new(0.0, h + 1.5, -1.0),
                    DQuat::IDENTITY,
                    DVec3::new(2.0, 0.1, 0.5),
                );
            }
        }
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        for _ in 0..5 {
            step(&mut w, &mut p, false);
        }
        (p, w)
    }
    fn step(w: &mut Walker, p: &mut Physics, press: bool) {
        w.step(
            p,
            &Stride {
                jump_pressed: press,
                jump_held: press,
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
    }
    #[test]
    fn apex_timing_no_double_jump_and_buffer() {
        let (mut p, mut w) = setup(None);
        let base = w.body.feet.y;
        step(&mut w, &mut p, true);
        let mut peak = base;
        let mut landed = 0;
        for t in 2..=60 {
            step(&mut w, &mut p, t == 12);
            peak = peak.max(w.body.feet.y);
            if w.body.grounded {
                landed = t;
                break;
            }
        }
        assert!((peak - base - 0.65).abs() < 0.01, "apex {}", peak - base);
        assert!((43..=45).contains(&landed), "landing tick {landed}");
        let distance = w.take_fall_distance().unwrap();
        assert!((distance - (peak - w.body.feet.y)).abs() < 1e-12);
        let (mut p, mut w) = setup(None);
        step(&mut w, &mut p, true);
        for t in 2..=44 {
            step(&mut w, &mut p, t == 42);
        }
        assert!(
            !w.body.grounded && w.body.fall > 3.0,
            "buffer jumps on landing: {:?}",
            w.body
        );
        let velocity = w.body.fall;
        assert!(w.take_fall_distance().is_some());
        assert_eq!(
            w.body.fall, velocity,
            "consuming impact must preserve the buffered jump"
        );
    }
    #[test]
    fn coyote_expires() {
        for ticks in [COYOTE_TICKS, COYOTE_TICKS + 1] {
            let (mut p, mut w) = setup(None);
            p.add_box(
                DVec3::new(0.0, 2.5, 0.0),
                DQuat::IDENTITY,
                DVec3::new(1.0, 2.5, 1.0),
            );
            w.body.feet.y = 5.02;
            w.body.grounded = true;
            for _ in 0..60 {
                w.step(
                    &mut p,
                    &Stride {
                        forward: true,
                        ..Stride::default()
                    },
                    &Gaits::default(),
                    0.1,
                );
                if !w.body.grounded {
                    break;
                }
            }
            assert!(!w.body.grounded && w.coyote > 0);
            for _ in 1..ticks {
                w.step(
                    &mut p,
                    &Stride {
                        forward: true,
                        ..Stride::default()
                    },
                    &Gaits::default(),
                    0.1,
                );
            }
            step(&mut w, &mut p, true);
            assert_eq!(w.body.fall > 0.0, ticks == COYOTE_TICKS);
        }
    }
    #[test]
    fn ledges_fit_and_replay() {
        for (height, roof, accepted) in
            [(0.7, false, true), (1.4, false, false), (0.7, true, false)]
        {
            let (mut p, mut w) = setup(Some((height, roof)));
            let stride = Stride {
                forward: true,
                jump_pressed: true,
                jump_held: true,
                ..Stride::default()
            };
            w.step(&mut p, &stride, &Gaits::default(), 0.1);
            assert_eq!(
                w.is_climbing(),
                accepted,
                "height {height} roof {roof}: {:?}",
                w.body
            );
            if accepted {
                for _ in 0..13 {
                    step(&mut w, &mut p, false);
                }
                let saved = ron::to_string(&w).unwrap();
                let mut loaded: Walker = ron::from_str(&saved).unwrap();
                for _ in 0..50 {
                    step(&mut w, &mut p, false);
                    step(&mut loaded, &mut p, false);
                    assert_eq!(
                        ron::to_string(&w).unwrap(),
                        ron::to_string(&loaded).unwrap()
                    );
                }
                assert!(w.body.grounded && (w.body.feet.y - height - 0.02).abs() < 0.01);
            } else {
                for _ in 0..100 {
                    w.step(
                        &mut p,
                        &Stride {
                            forward: true,
                            jump_held: true,
                            ..Stride::default()
                        },
                        &Gaits::default(),
                        0.1,
                    );
                }
                assert!(w.body.feet.y < height && !w.is_climbing());
            }
        }
    }
    #[test]
    fn mid_jump_save_continues_exactly() {
        let (mut p, mut w) = setup(None);
        step(&mut w, &mut p, true);
        for _ in 0..12 {
            step(&mut w, &mut p, false);
        }
        let mut loaded: Walker = ron::from_str(&ron::to_string(&w).unwrap()).unwrap();
        for _ in 0..70 {
            step(&mut w, &mut p, false);
            step(&mut loaded, &mut p, false);
            assert_eq!(
                ron::to_string(&w).unwrap(),
                ron::to_string(&loaded).unwrap()
            );
        }
    }

    #[test]
    fn buffer_boundary() {
        // The default jump lands on tick 43: a press counts its own tick.
        for (press, bounces) in [(39, true), (38, false)] {
            let (mut p, mut w) = setup(None);
            step(&mut w, &mut p, true);
            for tick in 2..=44 {
                step(&mut w, &mut p, tick == press);
            }
            assert_eq!(w.body.fall > 0.0, bounces, "press tick {press}");
            assert_eq!(w.body.grounded, !bounces);
        }
    }

    #[test]
    fn ordinary_landing_ignores_jump_history() {
        let (mut p, mut veteran) = setup(None);
        step(&mut veteran, &mut p, true);
        for _ in 0..60 {
            step(&mut veteran, &mut p, false);
        }
        veteran.take_fall_distance();
        let (_, mut novice) = setup(None);
        assert!(novice.airborne.is_none());
        for w in [&mut novice, &mut veteran] {
            w.body.feet.y = 2.0;
            w.body.grounded = false;
            w.body.fall = 0.0;
        }
        for _ in 0..120 {
            step(&mut novice, &mut p, false);
            step(&mut veteran, &mut p, false);
            if novice.body.grounded {
                assert_eq!(novice.movement_clip(), Some(MovementClip::Landing));
                assert_eq!(novice.movement_clip(), veteran.movement_clip());
                let distance = novice.take_fall_distance().unwrap();
                assert!(distance > 1.8 && distance < 2.1);
                assert_eq!(Some(distance), veteran.take_fall_distance());
                for _ in 0..8 {
                    assert_eq!(novice.movement_clip(), veteran.movement_clip());
                    step(&mut novice, &mut p, false);
                    step(&mut veteran, &mut p, false);
                }
                assert_eq!(novice.movement_clip(), None);
                return;
            }
        }
        panic!("fall never landed");
    }

    #[test]
    fn climb_grid_is_translation_invariant() {
        for endpoint in [
            DVec3::new(0.0, 0.72, -0.9),
            DVec3::new(0.0, 0.72, -0.95),
            DVec3::new(0.25, 0.72, -0.9),
        ] {
            // Exact grid endpoints isolate the scripted movement from ledge queries.
            let mut paths = Vec::new();
            for offset in [DVec3::ZERO, DVec3::new(12032.0, 0.0, -12032.0)] {
                let mut p = Physics::with_floating_origin();
                p.follow(offset);
                let (_, mut w) = setup(None);
                step(&mut w, &mut p, true);
                w.airborne.as_mut().unwrap().climb = Some(Climb {
                    from: offset
                        + DVec3::new(0.0, 0.02, 0.0)
                            .map(|v| (v * crate::FEET_GRID).round() / crate::FEET_GRID),
                    to: offset
                        + endpoint.map(|v| (v * crate::FEET_GRID).round() / crate::FEET_GRID),
                    tick: 0,
                });
                let mut path = Vec::new();
                for _ in 0..CLIMB_TICKS {
                    step(&mut w, &mut p, false);
                    assert_eq!(w.body.feet, crate::on_grid(w.body.feet));
                    path.push(w.body.feet - offset);
                }
                paths.push(path);
            }
            assert_eq!(paths[0], paths[1]);
        }
    }

    #[test]
    fn real_ledge_grid_is_translation_invariant() {
        // The two review diagnostics run first, followed by the full 200-case sweep.
        let cases =
            [(-0.40, 0.0), (-0.30, 0.0)]
                .into_iter()
                .chain((0..40).flat_map(|i| {
                    [-0.5, -0.25, 0.0, 0.25, 0.5].map(|x| (-0.40 + f64::from(i) * 0.02, x))
                }));
        for (yaw, start_x) in cases {
            let mut paths = Vec::new();
            let mut endpoints = Vec::new();
            for offset in [DVec3::ZERO, DVec3::new(12032.0, 0.0, -12032.0)] {
                let mut p = Physics::with_floating_origin();
                p.follow(offset);
                for (center, half) in [
                    (DVec3::new(0.0, -0.1, 0.0), DVec3::new(20.0, 0.1, 20.0)),
                    (DVec3::new(0.0, 0.35, -1.0), DVec3::new(2.0, 0.35, 0.5)),
                ] {
                    p.add_box(offset + center, DQuat::IDENTITY, half);
                }
                let mut w = Walker::new(
                    BODY,
                    offset + DVec3::new(start_x, 0.0, 0.0),
                    yaw,
                    0.0,
                    100.0,
                );
                for _ in 0..5 {
                    step(&mut w, &mut p, false);
                }
                w.step(
                    &mut p,
                    &Stride {
                        forward: true,
                        jump_pressed: true,
                        jump_held: true,
                        ..Stride::default()
                    },
                    &Gaits::default(),
                    0.1,
                );
                assert!(w.is_climbing(), "yaw {yaw}, start x {start_x}");
                endpoints.push(w.airborne.as_ref().unwrap().climb.as_ref().unwrap().to - offset);
                let mut path = Vec::new();
                for tick in 0..60 {
                    step(&mut w, &mut p, false);
                    assert_eq!(
                        w.body.feet,
                        crate::on_grid(w.body.feet),
                        "yaw {yaw}, start x {start_x}, tick {tick}"
                    );
                    path.push(w.body.feet - offset);
                }
                paths.push(path);
            }
            for (tick, (near, far)) in paths[0].iter().zip(&paths[1]).enumerate() {
                assert_eq!(near, far, "yaw {yaw}, start x {start_x}, tick {tick}");
            }
            assert_eq!(endpoints[0], endpoints[1], "yaw {yaw}, start x {start_x}");
        }
    }

    #[test]
    fn wading_allows_jump() {
        use crate::{Stroke, Swimmer, Swims, WaterMode};
        use oxel_core::{Area, Pool, Water, WaterBody, glam::DVec2};
        let (mut p, w) = setup(None);
        let water = Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface: 0.8,
                area: Area::Rect {
                    min: DVec2::splat(-20.0),
                    max: DVec2::splat(20.0),
                },
            })],
        };
        let swims = Swims::default();
        let mut swimmer = Swimmer::new(w, &swims);
        swimmer.step(
            &mut p,
            &water,
            &Stroke::default(),
            &Gaits::default(),
            &swims,
            0.1,
        );
        assert_eq!(swimmer.mode, WaterMode::Wading);
        let base = swimmer.walker.body.feet.y;
        swimmer.step(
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
            &swims,
            0.1,
        );
        assert!(swimmer.walker.body.feet.y > base);
        assert!(swimmer.walker.body.fall > 3.0);
        assert_eq!(swimmer.walker.movement_clip(), Some(MovementClip::Takeoff));
    }
}
