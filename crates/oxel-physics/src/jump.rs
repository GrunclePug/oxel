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
/// Optional jump history; absent until the first press, preserving old dumps.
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

    /// Takes the most recent landing distance once, in metres from the apex.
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
            let next =
                climb.from.lerp(high, ease(t * 2.0)) + (climb.to - high) * ease(t * 2.0 - 1.0);
            self.body.feet = next;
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
                        to,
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
        if let Some(state) = &mut a {
            if !grounded && self.body.grounded {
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
            from + direction * 0.3,
            HitFilter::WORLD,
        )?;
        if wall.normal.y.abs() > 0.2 {
            return None;
        }
        let high = from + ahead + DVec3::Y * (max + 0.04);
        let hit = physics.shape_cast(
            probe(capsule),
            high,
            high - DVec3::Y * max,
            HitFilter::WORLD,
        )?;
        let to = high - DVec3::Y * hit.distance + DVec3::Y * 0.02;
        if hit.normal.y < 0.7 || to.y - from.y <= 0.15 || to.y - from.y > max + 0.001 {
            return None;
        }
        let corner = from.with_y(to.y);
        if physics.overlaps_capsule(capsule, to)
            || physics
                .shape_cast(
                    probe(capsule),
                    from + DVec3::Y * 0.03,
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
        for ticks in [2, 8] {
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
            assert_eq!(w.body.fall > 0.0, ticks == 2);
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
}
