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

/// Room over a body's head that makes a wall worth climbing, in tiles.
const HEADROOM: f64 = 1.0;
/// The share of a jump's speed that a jump off a wall has upward.
const KICK: f64 = 0.85;
/// How fast a body goes over the top of a wall it climbed, in tiles per second.
const OVER: f64 = 9.0;

/// How a body walks, jumps, climbs and flies. Speeds are in tiles per second.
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
    /// Climbing speed on ladders.
    pub climb: f64,
    /// Climbing speed on bare walls, or 0 for a body that can't.
    pub wall: f64,
    /// Upward speed gained per second of thrust, with gravity already taken off.
    pub thrust: f64,
    /// Top speed that thrust reaches upward.
    pub rise: f64,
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
            wall: 0.0,
            thrust: 0.0,
            rise: 0.0,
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
    /// Whether pushing against a wall climbs it. `up` does so either way.
    pub grip: bool,
    /// Whether to fly. It begins where a jump stops rising.
    pub thrust: bool,
}

/// What a walker remembers between ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stride {
    late: u8,
    early: u8,
    rising: bool,
    /// Whether it holds on to a ladder.
    pub climbing: bool,
    /// The side of the wall it holds on to: -1 for left, 1 for right, or 0.
    #[serde(default)]
    pub wall: i8,
    /// Whether it flew in the last tick.
    #[serde(default)]
    pub flying: bool,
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
        let ground = body.grounded || self.climbing || self.wall != 0;
        let accel = if ground { legs.accel } else { legs.air_accel };
        let gap = steer.x.clamp(-1.0, 1.0) * legs.speed - body.vel.x;
        body.vel.x += gap.clamp(-accel * dt, accel * dt);

        self.late = if ground {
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
        let from = std::mem::take(&mut self.wall);
        if !jumped && !self.climbing {
            self.wall = self.reach(from, body, legs, steer, grid, set);
        }
        self.flying = false;
        if jumped {
            body.vel.y = -legs.jump;
            if from != 0 {
                body.vel = DVec2::new(-f64::from(from) * legs.speed, -legs.jump * KICK);
            }
            (self.late, self.early) = (0, 0);
            self.rising = true;
        } else if self.wall != 0 {
            body.vel.y = Self::on_wall(self.wall, steer) * legs.wall;
            self.rising = false;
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
            self.flying = steer.thrust && legs.thrust > 0.0 && !self.rising && !body.grounded;
            if self.flying {
                // Never slower than it already rises, so a jump keeps its speed.
                let top = body.vel.y.min(-legs.rise);
                body.vel.y = (body.vel.y - legs.thrust * dt).max(top);
            } else {
                body.vel.y = (body.vel.y + legs.gravity * dt).min(legs.fall);
            }
            // Climbing on past the end of a wall leads onto its top.
            let side = f64::from(from);
            if from != 0 && Self::on_wall(from, steer) < 0.0 && steer.x * side >= 0.0 {
                body.vel.x = side * body.vel.x.abs().max(OVER);
            }
        }
        body.step(grid, set, dt, steer.down);
        jumped
    }

    /// Which way a body on a wall goes: up (-1), down (1) or nowhere.
    fn on_wall(side: i8, steer: Steer) -> f64 {
        let push = steer.grip && steer.x * f64::from(side) > 0.0;
        match (steer.down, steer.up || push) {
            (true, _) => 1.0,
            (false, true) => -1.0,
            (false, false) => 0.0,
        }
    }

    /// The side of the wall it holds on to from now on, given the one before.
    fn reach(
        &self,
        from: i8,
        body: &Body,
        legs: &Legs,
        steer: Steer,
        grid: &Grid,
        set: &TileSet,
    ) -> i8 {
        if legs.wall <= 0.0 {
            return 0;
        }
        let near = |side: i8| body.beside(grid, set, f64::from(side));
        let floor = !body.fits(grid, set, DVec2::new(0.0, TOUCH));
        if from != 0 {
            let away = steer.x * f64::from(from) < 0.0;
            let done = floor && Self::on_wall(from, steer) >= 0.0;
            return if near(from) && !away && !done {
                from
            } else {
                0
            };
        }
        // A jump or a flight goes on until it is slower than climbing.
        if steer.down || body.vel.y < -legs.wall {
            return 0;
        }
        let push = match steer.x {
            x if x > 0.0 => 1,
            x if x < 0.0 => -1,
            _ => 0,
        };
        if push != 0 && near(push) {
            // At the end of a low tunnel there is nowhere to go.
            let room = !floor || body.fits(grid, set, DVec2::new(0.0, -HEADROOM));
            return if steer.up || steer.grip && room {
                push
            } else {
                0
            };
        }
        match push {
            0 if steer.up => [-1, 1].into_iter().find(|&side| near(side)).unwrap_or(0),
            _ => 0,
        }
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

    /// Legs that climb walls and fly.
    const TREADS: Legs = Legs {
        speed: 11.0,
        accel: 90.0,
        air_accel: 55.0,
        jump: 21.0,
        gravity: 62.0,
        fall: 40.0,
        climb: 0.0,
        wall: 6.0,
        thrust: 60.0,
        rise: 12.0,
    };

    impl Walker {
        fn drive(&mut self, ticks: u32, steer: Steer) {
            for t in 0..ticks {
                let steer = Steer {
                    jump: steer.jump && t == 0,
                    ..steer
                };
                let (grid, set) = (&self.grid, &self.set);
                self.stride
                    .walk(&mut self.body, &TREADS, steer, grid, set, DT);
            }
        }
    }

    const CLIFF: [&str; 10] = [
        "............................",
        "............................",
        "............................",
        ".............###############",
        ".............###############",
        ".............###############",
        ".............###############",
        ".............###############",
        ".............###############",
        "############################",
    ];

    const RIGHT: Steer = Steer {
        x: 1.0,
        up: false,
        down: false,
        jump: false,
        hold: false,
        grip: true,
        thrust: false,
    };

    #[test]
    fn climbs_a_wall_holds_on_and_goes_over_the_top() {
        for steer in [
            RIGHT,
            Steer {
                x: 0.0,
                up: true,
                ..RIGHT
            },
        ] {
            let mut w = Walker::new(&CLIFF, 12.3, 9.0);
            w.drive(30, steer);
            assert_eq!(w.stride.wall, 1);
            let feet = w.body.feet().y;
            assert!((6.0..7.0).contains(&feet), "{feet}");
            w.drive(60, Steer { x: 0.0, ..RIGHT });
            assert_eq!(w.body.feet().y, feet, "holds on with no keys");
            w.drive(60, steer);
            assert_eq!(w.body.feet().y, 3.0, "stands on top");
            assert!(w.body.pos.x > 13.0 && w.stride.wall == 0);
        }
    }

    #[test]
    fn lets_go_of_a_wall_away_from_it_at_the_ground_and_by_a_jump() {
        let start = || {
            let mut w = Walker::new(&CLIFF, 12.3, 9.0);
            w.drive(40, RIGHT);
            assert_eq!(w.stride.wall, 1);
            w
        };
        let mut w = start();
        w.drive(40, Steer { x: -1.0, ..RIGHT });
        assert!(w.stride.wall == 0 && w.body.grounded);

        let mut w = start();
        w.drive(
            60,
            Steer {
                x: 0.0,
                down: true,
                ..RIGHT
            },
        );
        assert_eq!((w.stride.wall, w.body.feet().y), (0, 9.0));

        let mut w = start();
        let feet = w.body.feet().y;
        w.drive(
            8,
            Steer {
                x: 0.0,
                jump: true,
                hold: true,
                ..RIGHT
            },
        );
        assert!(w.body.pos.x < 12.0 && w.body.feet().y < feet - 1.0);
    }

    #[test]
    fn a_low_tunnel_or_a_loose_grip_keeps_it_on_the_ground() {
        let tunnel = ["########", "....####", "....####", "....####", "########"];
        let mut w = Walker::new(&tunnel, 2.0, 4.0);
        w.drive(40, RIGHT);
        assert_eq!((w.stride.wall, w.body.feet().y), (0, 4.0));

        let mut w = Walker::new(&CLIFF, 12.3, 9.0);
        w.drive(
            40,
            Steer {
                grip: false,
                ..RIGHT
            },
        );
        assert_eq!((w.stride.wall, w.body.feet().y), (0, 9.0));
    }

    #[test]
    fn it_flies_where_a_jump_ends_and_no_faster_than_it_may() {
        let sky = ["......"; 60];
        let mut rows = sky.to_vec();
        rows.push("######");
        let mut w = Walker::new(&rows, 3.0, 60.0);
        let up = Steer {
            x: 0.0,
            jump: true,
            hold: true,
            thrust: true,
            ..RIGHT
        };
        w.drive(5, up);
        assert!(!w.stride.flying, "the jump comes first");
        let hold = Steer { jump: false, ..up };
        w.drive(90, hold);
        assert!(w.stride.flying);
        assert_eq!(w.body.vel.y, -TREADS.rise);
        w.drive(120, Steer { x: 0.0, ..RIGHT });
        assert!(!w.stride.flying && w.body.grounded);
    }
}
