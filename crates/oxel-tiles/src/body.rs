use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::grid::{Grid, Shape, TilePos, TileSet};

/// Overlap ignored between a body and the tile it touches.
const SKIN: f64 = 1e-6;
/// How near a wall has to be to touch the body, in tiles.
const TOUCH: f64 = 0.02;
/// The tallest ledge a walking body climbs without a jump, in tiles.
const STEP: f64 = 1.0;
/// The farthest a body moves between collision checks, in tiles.
const STRIDE: f64 = 0.4;
/// How much of a climbed ledge the drawing still has to catch up on after a tick.
const SETTLE: f64 = 0.7;

/// How far feet may be from a moving floor and still stand on it, in tiles.
const REST: f64 = 0.05;

/// A floor that moves by itself, such as that of a lift. It holds bodies that
/// come from above, like a platform. Places are in tiles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Floor {
    /// Where it begins.
    pub left: f64,
    /// Where it ends.
    pub right: f64,
    /// Its top.
    pub y: f64,
    /// Its top before it moved this tick.
    pub was: f64,
}

/// An upright box that moves through a [`Grid`] and collides with it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    /// Its middle, in tiles.
    pub pos: DVec2,
    /// Where it was before the last step, for drawing between ticks.
    pub prev: DVec2,
    /// Half its width and height.
    pub half: DVec2,
    /// Velocity in tiles per second.
    pub vel: DVec2,
    /// Whether it stands on something.
    pub grounded: bool,
    /// How far below its middle it is drawn while it climbs a ledge.
    pub lift: f64,
    /// `lift` before the last step.
    pub prev_lift: f64,
}

impl Body {
    /// A body of `size` tiles standing still with its feet at `feet`.
    pub fn standing(feet: DVec2, size: DVec2) -> Self {
        let half = size / 2.0;
        let pos = feet - DVec2::new(0.0, half.y);
        Self {
            pos,
            prev: pos,
            half,
            vel: DVec2::ZERO,
            grounded: false,
            lift: 0.0,
            prev_lift: 0.0,
        }
    }

    /// The middle of its lower edge.
    pub fn feet(&self) -> DVec2 {
        self.pos + DVec2::new(0.0, self.half.y)
    }

    /// Where to draw its middle, `alpha` of the way from the last tick to this one.
    pub fn drawn(&self, alpha: f64) -> DVec2 {
        let lift = self.prev_lift + (self.lift - self.prev_lift) * alpha;
        self.prev.lerp(self.pos, alpha) + DVec2::new(0.0, lift)
    }

    /// The tiles it overlaps, row by row.
    pub fn tiles(&self) -> impl Iterator<Item = TilePos> + use<> {
        let (min, max) = span(self.pos, self.half);
        (min.y..=max.y).flat_map(move |y| (min.x..=max.x).map(move |x| TilePos::new(x, y)))
    }

    /// Whether something solid is right beside it, to the right for a positive
    /// `side` and to the left for a negative one.
    pub fn beside(&self, grid: &Grid, set: &TileSet, side: f64) -> bool {
        let to = self.pos + DVec2::new(side.signum() * TOUCH, 0.0);
        blocked(grid, set, to, self.half)
    }

    /// Whether it would fit `by` tiles from where it is.
    pub fn fits(&self, grid: &Grid, set: &TileSet, by: DVec2) -> bool {
        !blocked(grid, set, self.pos + by, self.half)
    }

    /// Moves by its velocity for `dt` seconds. Walls and floors stop it, a
    /// walking body climbs single tiles, and `drop` lets it fall through platforms.
    pub fn step(&mut self, grid: &Grid, set: &TileSet, dt: f64, drop: bool) {
        self.prev = self.pos;
        self.prev_lift = self.lift;
        self.lift *= SETTLE;
        if self.lift < 0.01 {
            self.lift = 0.0;
        }
        let walking = self.grounded;
        self.grounded = false;
        let far = self.vel.abs().max_element() * dt;
        let parts = (far / STRIDE).ceil().max(1.0);
        let mut left = parts;
        while left >= 1.0 {
            left -= 1.0;
            self.move_x(grid, set, self.vel.x * dt / parts, walking);
            self.move_y(grid, set, self.vel.y * dt / parts, drop);
        }
    }

    /// Stands on a floor that has just moved, and moves along with it. It has
    /// to be called after [`Body::step`]. Returns whether the body is on the
    /// floor: its feet were there or came down through it, it isn't on its way
    /// up, and there is room for it where the floor is now.
    pub fn stand_on(&mut self, floor: Floor, grid: &Grid, set: &TileSet) -> bool {
        let over = self.pos.x + self.half.x > floor.left && self.pos.x - self.half.x < floor.right;
        let above = self.prev.y + self.half.y - floor.was;
        let stood = above.abs() <= REST;
        let landed = above < 0.0 && self.pos.y + self.half.y >= floor.y;
        if !over || self.vel.y < 0.0 || !(stood || landed) {
            return false;
        }
        let to = DVec2::new(self.pos.x, floor.y - self.half.y);
        if blocked(grid, set, to, self.half) {
            return false;
        }
        self.pos = to;
        self.vel.y = 0.0;
        self.grounded = true;
        true
    }

    fn move_x(&mut self, grid: &Grid, set: &TileSet, dx: f64, walking: bool) {
        if dx == 0.0 {
            return;
        }
        let to = self.pos + DVec2::new(dx, 0.0);
        if !blocked(grid, set, to, self.half) {
            self.pos = to;
            return;
        }
        if walking || self.grounded {
            // The ledge's top is the tile edge just above the feet.
            let feet = self.pos.y + self.half.y;
            let rise = feet - ((feet - SKIN).ceil() - 1.0);
            let up = to - DVec2::new(0.0, rise);
            if rise <= STEP + SKIN && !blocked(grid, set, up, self.half) {
                self.pos = up;
                self.lift += rise;
                return;
            }
        }
        // Rest against the tile that is in the way.
        self.pos.x = if dx > 0.0 {
            (to.x + self.half.x - SKIN).floor() - self.half.x
        } else {
            (to.x - self.half.x + SKIN).ceil() + self.half.x
        };
        self.vel.x = 0.0;
    }

    fn move_y(&mut self, grid: &Grid, set: &TileSet, dy: f64, drop: bool) {
        if dy == 0.0 {
            return;
        }
        let to = self.pos + DVec2::new(0.0, dy);
        if dy < 0.0 {
            if blocked(grid, set, to, self.half) {
                self.pos.y = (to.y - self.half.y + SKIN).ceil() + self.half.y;
                self.vel.y = 0.0;
            } else {
                self.pos = to;
            }
            return;
        }
        let row = (to.y + self.half.y - SKIN).floor();
        // A platform only holds feet that come from above it.
        let above = self.pos.y + self.half.y <= row + SKIN;
        if blocked(grid, set, to, self.half)
            || (above && !drop && self.over_platform(grid, set, row))
        {
            self.pos.y = row - self.half.y;
            self.vel.y = 0.0;
            self.grounded = true;
        } else {
            self.pos = to;
        }
    }

    fn over_platform(&self, grid: &Grid, set: &TileSet, row: f64) -> bool {
        let (min, max) = span(self.pos, self.half);
        (min.x..=max.x).any(|x| {
            // A row inside or near the grid, so the cast is exact.
            let pos = TilePos::new(x, row as i32);
            match grid.shape(set, pos) {
                Shape::Platform => true,
                Shape::Ladder => grid.shape(set, pos.offset(0, -1)) != Shape::Ladder,
                _ => false,
            }
        })
    }
}

/// The first and last tiles a box overlaps.
fn span(pos: DVec2, half: DVec2) -> (TilePos, TilePos) {
    let skin = DVec2::splat(SKIN);
    (
        TilePos::at(pos - half + skin),
        TilePos::at(pos + half - skin),
    )
}

fn blocked(grid: &Grid, set: &TileSet, pos: DVec2, half: DVec2) -> bool {
    let (min, max) = span(pos, half);
    (min.y..=max.y).any(|y| (min.x..=max.x).any(|x| grid.solid(set, TilePos::new(x, y))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::{set, world};

    const DT: f64 = 1.0 / 60.0;

    fn body(x: f64, feet: f64) -> Body {
        Body::standing(DVec2::new(x, feet), DVec2::new(0.8, 1.8))
    }

    #[test]
    fn falls_lands_and_stays_put() {
        let (set, grid) = (set(), world(&["...", "...", "...", "...", "###"]));
        let mut b = body(1.5, 2.0);
        for _ in 0..120 {
            b.vel.y += 40.0 * DT;
            b.step(&grid, &set, DT, false);
        }
        assert!(b.grounded);
        assert_eq!(b.feet().y, 4.0);
        assert_eq!(b.vel.y, 0.0);
    }

    #[test]
    fn nothing_tunnels_through_a_tile() {
        let (set, grid) = (set(), world(&["....", "....", "####", "....", "...."]));
        for speed in [5.0, 60.0, 600.0, 6000.0] {
            let mut b = body(1.5, 1.9);
            b.vel.y = speed;
            b.step(&grid, &set, DT, false);
            assert!(b.feet().y <= 2.0, "{speed}: {}", b.feet().y);
        }
        let (set, grid) = (set, world(&["..#..", "..#..", "#####"]));
        for speed in [5.0, 60.0, 600.0, 6000.0] {
            let mut b = body(0.5, 2.0);
            b.vel.x = speed;
            for _ in 0..30 {
                b.step(&grid, &set, DT, false);
            }
            assert!(b.pos.x + b.half.x <= 2.0, "{speed}: {}", b.pos.x);
        }
    }

    #[test]
    fn walks_up_one_tile_but_not_two() {
        let set = set();
        for (rows, x, feet) in [
            (["......", "......", "...###", "######"], 5.0, 2.0),
            (["......", "...###", "...###", "######"], 2.6, 3.0),
            // A one-tile ledge under a ceiling too low to stand under.
            (["......", "...###", "......", "######"], 2.6, 3.0),
        ] {
            let grid = world(&rows);
            let mut b = body(1.0, 3.0);
            for _ in 0..60 {
                b.vel.x = 4.0;
                b.vel.y += 40.0 * DT;
                b.step(&grid, &set, DT, false);
            }
            assert_eq!(b.feet().y, feet, "{rows:?}");
            assert!((b.pos.x - x).abs() < 0.61, "{rows:?}: {}", b.pos.x);
        }
    }

    #[test]
    fn a_climbed_ledge_is_drawn_smoothly() {
        let (set, grid) = (set(), world(&["....", "....", "..##", "####"]));
        let mut b = body(1.0, 3.0);
        let mut last = b.drawn(1.0).y;
        for _ in 0..60 {
            b.vel.x = 4.0;
            b.vel.y += 40.0 * DT;
            b.step(&grid, &set, DT, false);
            let y = b.drawn(1.0).y;
            assert!((y - last).abs() < 0.35, "jumped from {last} to {y}");
            last = y;
        }
        assert_eq!(b.feet().y, 2.0);
    }

    #[test]
    fn platforms_hold_from_above_only() {
        let (set, grid) = (set(), world(&["...", "...", "---", "...", "...", "###"]));
        let mut b = body(1.5, 1.5);
        for _ in 0..60 {
            b.vel.y += 40.0 * DT;
            b.step(&grid, &set, DT, false);
        }
        assert_eq!(b.feet().y, 2.0);
        b.vel.y = 1.0;
        b.step(&grid, &set, DT, true);
        for _ in 0..60 {
            b.vel.y += 40.0 * DT;
            b.step(&grid, &set, DT, false);
        }
        assert_eq!(b.feet().y, 5.0, "fell through and landed on the floor");
        b.vel.y = -30.0;
        for _ in 0..7 {
            b.step(&grid, &set, DT, false);
        }
        assert!(b.feet().y < 2.0, "rose through it: {}", b.feet().y);
    }

    #[test]
    fn a_moving_floor_carries_what_stands_on_it() {
        let (set, grid) = (set(), world(&["#....", "#....", "#....", "#....", "#...."]));
        // Falls onto it, and goes down with it faster than it falls by itself.
        let mut b = body(2.5, 1.9);
        let mut floor = Floor {
            left: 2.0,
            right: 4.0,
            y: 2.0,
            was: 2.0,
        };
        let mut tick = |b: &mut Body, by: f64, vel: Option<f64>| {
            floor.was = floor.y;
            floor.y += by;
            b.vel.y = vel.unwrap_or(b.vel.y + 40.0 * DT);
            b.step(&grid, &set, DT, false);
            let on = b.stand_on(floor, &grid, &set);
            (on, b.feet().y - floor.y)
        };
        while !tick(&mut b, 0.0, None).0 {}
        for _ in 0..6 {
            assert_eq!(tick(&mut b, 0.4, None), (true, 0.0));
        }
        for _ in 0..6 {
            assert_eq!(tick(&mut b, -0.4, None), (true, 0.0));
        }
        assert!(b.grounded && b.vel.y == 0.0);
        // A jump leaves it, and beside it there is nothing to stand on.
        assert!(!tick(&mut b, 0.0, Some(-12.0)).0);
        let mut b = body(1.5, 2.0);
        assert!(!tick(&mut b, 0.0, None).0);
        // It takes along what it comes up under, but not what it passes on
        // its way down.
        let mut b = body(2.5, 1.9);
        assert_eq!(tick(&mut b, -0.5, None), (true, 0.0));
        let mut b = body(2.5, 3.0);
        assert!(!tick(&mut b, 0.5, None).0);
    }
}
