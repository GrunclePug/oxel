use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::body::Body;
use crate::grid::{Grid, Shape, TilePos, TileSet};

/// Ticks after leaving a ledge in which a jump still works.
const LATE: u8 = 6;
/// Ticks before landing in which a pressed jump is remembered.
const EARLY: u8 = 7;

/// How near the feet must be to a ladder to climb it, in tiles.
const TOUCH: f64 = 0.05;

/// How a body walks, jumps and climbs. Speeds are in tiles per second.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Legs {
    /// Top walking speed.
    pub speed: f64,
    /// Speed gained per second on the ground.
    pub accel: f64,
    /// Speed gained per second in the air.
    pub air_accel: f64,
    /// Upward speed of a jump.
    pub jump: f64,
    /// Downward speed gained per second.
    pub gravity: f64,
    /// Top falling speed.
    pub fall: f64,
    /// Climbing speed.
    pub climb: f64,
}

impl Default for Legs {
    fn default() -> Self {
        Self {
            speed: 11.0,
            accel: 90.0,
            air_accel: 55.0,
            jump: 21.0,
            gravity: 62.0,
            fall: 40.0,
            climb: 9.0,
        }
    }
}

/// What the player wants this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steer {
    /// Left (-1) to right (1).
    pub x: f64,
    /// Whether up is held.
    pub up: bool,
    /// Whether down is held: climbs down and drops through platforms.
    pub down: bool,
    /// Whether jump went down this tick.
    pub jump: bool,
    /// Whether jump is held. Letting go early makes a lower jump.
    pub hold: bool,
}

/// What a walker remembers between ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stride {
    late: u8,
    early: u8,
    rising: bool,
    /// Whether it holds on to a ladder.
    pub climbing: bool,
}

impl Stride {
    /// Moves `body` for one tick of `dt` seconds. Returns whether it jumped.
    pub fn walk(
        &mut self,
        body: &mut Body,
        legs: &Legs,
        steer: Steer,
        grid: &Grid,
        set: &TileSet,
        dt: f64,
    ) -> bool {
        let accel = if body.grounded || self.climbing {
            legs.accel
        } else {
            legs.air_accel
        };
        let gap = steer.x.clamp(-1.0, 1.0) * legs.speed - body.vel.x;
        body.vel.x += gap.clamp(-accel * dt, accel * dt);

        self.late = if body.grounded || self.climbing {
            LATE
        } else {
            self.late.saturating_sub(1)
        };
        self.early = if steer.jump {
            EARLY
        } else {
            self.early.saturating_sub(1)
        };

        // Up works until the feet clear the top, and down starts from standing on it.
        let toes = if steer.down { TOUCH } else { -TOUCH };
        let ladder = [body.pos, body.feet() + DVec2::new(0.0, toes)]
            .into_iter()
            .any(|at| grid.shape(set, TilePos::at(at)) == Shape::Ladder);
        self.climbing = ladder && (self.climbing || steer.up || steer.down) && !steer.jump;

        let jumped = self.early > 0 && self.late > 0;
        if jumped {
            body.vel.y = -legs.jump;
            (self.late, self.early) = (0, 0);
            self.rising = true;
        } else if self.climbing {
            let y = f64::from(u8::from(steer.down)) - f64::from(u8::from(steer.up));
            body.vel.y = y * legs.climb;
            self.rising = false;
        } else {
            if self.rising && !steer.hold && body.vel.y < 0.0 {
                body.vel.y *= 0.5;
                self.rising = false;
            }
            self.rising &= body.vel.y < 0.0;
            body.vel.y = (body.vel.y + legs.gravity * dt).min(legs.fall);
        }
        body.step(grid, set, dt, steer.down);
        jumped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::{set, world};

    const DT: f64 = 1.0 / 60.0;

    struct Walker {
        body: Body,
        stride: Stride,
        grid: Grid,
        set: TileSet,
    }

    impl Walker {
        fn new(rows: &[&str], x: f64, feet: f64) -> Self {
            let mut w = Self {
                body: Body::standing(DVec2::new(x, feet), DVec2::new(1.4, 2.4)),
                stride: Stride::default(),
                grid: world(rows),
                set: set(),
            };
            w.tick(Steer::default());
            w
        }

        fn tick(&mut self, steer: Steer) -> bool {
            self.stride.walk(
                &mut self.body,
                &Legs::default(),
                steer,
                &self.grid,
                &self.set,
                DT,
            )
        }

        /// The height gained by a jump held for `hold` ticks.
        fn jump(&mut self, hold: u32) -> f64 {
            let from = self.body.feet().y;
            let mut top = from;
            for t in 0..90 {
                self.tick(Steer {
                    jump: t == 0,
                    hold: t < hold,
                    ..Steer::default()
                });
                top = top.min(self.body.feet().y);
            }
            assert_eq!(self.body.feet().y, from, "landed where it left");
            from - top
        }
    }

    const FIELD: [&str; 10] = [
        "............",
        "............",
        "............",
        "............",
        "............",
        "............",
        "............",
        "............",
        "............",
        "############",
    ];

    #[test]
    fn holding_jump_goes_higher() {
        let mut w = Walker::new(&FIELD, 6.0, 9.0);
        let (tap, hold) = (w.jump(2), w.jump(60));
        assert!((3.0..4.0).contains(&hold), "{hold}");
        assert!(tap < hold * 0.6, "{tap} against {hold}");
    }

    #[test]
    fn walks_at_its_speed_and_stops() {
        let mut w = Walker::new(&FIELD, 1.0, 9.0);
        for _ in 0..30 {
            w.tick(Steer {
                x: 1.0,
                ..Steer::default()
            });
        }
        assert_eq!(w.body.vel.x, Legs::default().speed);
        for _ in 0..15 {
            w.tick(Steer::default());
        }
        assert_eq!(w.body.vel.x, 0.0);
    }

    #[test]
    fn a_jump_just_after_a_ledge_or_before_landing_still_counts() {
        let rows = [
            "........", "........", "........", "###.....", "........", "........", "########",
        ];
        let walk = Steer {
            x: 1.0,
            ..Steer::default()
        };
        let jump = Steer {
            jump: true,
            hold: true,
            ..walk
        };
        let mut w = Walker::new(&rows, 1.5, 3.0);
        while w.body.grounded {
            w.tick(walk);
        }
        w.tick(walk);
        assert!(w.tick(jump), "late");
        assert!(!w.tick(jump), "once only");

        let mut w = Walker::new(&FIELD, 6.0, 6.0);
        while w.body.feet().y < 8.0 {
            w.tick(Steer::default());
        }
        assert!(!w.tick(jump));
        assert!((0..EARLY).any(|_| w.tick(Steer::default())), "early");
    }

    #[test]
    fn climbs_a_ladder_holds_on_and_stands_on_top() {
        let rows = [
            "......", "......", "......", "..H...", "..H...", "..H...", "..H...", "######",
        ];
        let mut w = Walker::new(&rows, 2.5, 7.0);
        let up = Steer {
            up: true,
            ..Steer::default()
        };
        let still = Steer::default();
        for _ in 0..8 {
            w.tick(up);
        }
        let y = w.body.pos.y;
        assert!(y < 4.8, "{y}");
        for _ in 0..30 {
            w.tick(still);
        }
        assert_eq!(w.body.pos.y, y, "holds on with no keys");
        assert!(w.stride.climbing);
        for _ in 0..60 {
            w.tick(up);
        }
        assert!(w.body.grounded);
        assert_eq!(w.body.feet().y, 3.0, "stands on top");
        for _ in 0..10 {
            w.tick(Steer {
                down: true,
                ..still
            });
        }
        assert!(
            w.stride.climbing && w.body.feet().y > 4.0,
            "climbs back down"
        );
        for _ in 0..90 {
            w.tick(Steer { x: 1.0, ..still });
        }
        assert!(!w.stride.climbing);
        assert_eq!(w.body.feet().y, 7.0, "fell off the side");
    }
}
