use glam::DVec2;

use crate::body::Body;
use crate::grid::{Grid, TilePos, TileSet};

/// The first solid tile on the straight line from `from` to `to`, ends included.
/// `None` if the way is clear. The world's edges count as clear.
pub fn first_solid(grid: &Grid, set: &TileSet, from: DVec2, to: DVec2) -> Option<TilePos> {
    if !from.is_finite() || !to.is_finite() {
        return None;
    }
    let (mut pos, end) = (TilePos::at(from), TilePos::at(to));
    let way = to - from;
    // Along each axis: which way it steps, how far to its first edge and between edges,
    // as fractions of the line.
    let axis = |from: f64, way: f64, tile: i32| {
        if way > 0.0 {
            (1, (f64::from(tile) + 1.0 - from) / way, 1.0 / way)
        } else if way < 0.0 {
            (-1, (f64::from(tile) - from) / way, -1.0 / way)
        } else {
            (0, f64::INFINITY, f64::INFINITY)
        }
    };
    let (step_x, mut next_x, gap_x) = axis(from.x, way.x, pos.x);
    let (step_y, mut next_y, gap_y) = axis(from.y, way.y, pos.y);
    let steps = pos.x.abs_diff(end.x).saturating_add(pos.y.abs_diff(end.y));
    for _ in 0..=steps {
        if grid.get(pos).is_some() && grid.solid(set, pos) {
            return Some(pos);
        }
        if next_x < next_y {
            pos.x += step_x;
            next_x += gap_x;
        } else {
            pos.y += step_y;
            next_y += gap_y;
        }
    }
    None
}

/// The next tile to dig so that `body` fits through on its way along `way`,
/// which is as long as the body can reach. `None` if nothing is in its way.
///
/// The way is taken as the nearest of the eight directions, so a tunnel that is
/// roughly level doesn't eat into its floor.
pub fn in_the_way(grid: &Grid, set: &TileSet, body: &Body, way: DVec2) -> Option<TilePos> {
    let far = way.length();
    if !far.is_finite() || far == 0.0 {
        return None;
    }
    // A slope under a half counts as level, and over two as upright.
    let axis = |along: f64, across: f64| {
        if along.abs() * 2.0 < across.abs() {
            0.0
        } else {
            along.signum()
        }
    };
    let step = DVec2::new(axis(way.x, way.y), axis(way.y, way.x)).normalize() * 0.25;
    let mut moved = *body;
    let mut left = far;
    while left > 0.0 {
        left -= 0.25;
        moved.pos += step;
        let near = |pos: TilePos| pos.center().distance_squared(moved.pos);
        let blocking = moved.tiles().filter(|&pos| grid.solid(set, pos));
        // The nearest first; `min_by` keeps the top left one of equals.
        let next = blocking.min_by(|&a, &b| near(a).total_cmp(&near(b)));
        if next.is_some() {
            return next.filter(|&pos| grid.get(pos).is_some());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::{set, world};

    #[test]
    fn stops_at_the_first_tile_in_every_direction() {
        let (set, grid) = (set(), world(&["#####", "#...#", "#...#", "#...#", "#####"]));
        let from = DVec2::new(2.5, 2.4);
        for (to, want) in [
            ((9.5, 2.4), Some((4, 2))),
            ((-9.0, 2.4), Some((0, 2))),
            ((2.5, -9.0), Some((2, 0))),
            ((2.5, 9.0), Some((2, 4))),
            ((4.5, 4.5), Some((4, 3))),
            ((4.5, 4.9), Some((3, 4))),
            ((3.4, 1.2), None),
            ((2.5, 2.4), None),
        ] {
            let hit = first_solid(&grid, &set, from, DVec2::new(to.0, to.1));
            assert_eq!(hit, want.map(|(x, y)| TilePos::new(x, y)), "{to:?}");
        }
    }

    #[test]
    fn a_line_that_starts_in_rock_or_leaves_the_world_is_fine() {
        let (set, grid) = (set(), world(&["#..", "..."]));
        let hit = first_solid(&grid, &set, DVec2::splat(0.5), DVec2::new(2.5, 0.5));
        assert_eq!(hit, Some(TilePos::new(0, 0)));
        let away = DVec2::new(500.0, -300.0);
        assert_eq!(first_solid(&grid, &set, DVec2::new(1.5, 1.5), away), None);
        let nan = DVec2::splat(f64::NAN);
        assert_eq!(first_solid(&grid, &set, DVec2::ONE, nan), None);
    }

    /// Digs along `way` until the body gets through, moving it as it can.
    fn tunnel(rows: &[&str], x: f64, feet: f64, way: DVec2) -> (Body, Vec<(i32, i32)>) {
        let (set, mut grid) = (set(), world(rows));
        let mut body = Body::standing(DVec2::new(x, feet), DVec2::new(1.25, 2.4));
        let mut dug = Vec::new();
        for _ in 0..200 {
            if let Some(pos) = in_the_way(&grid, &set, &body, way) {
                dug.push((pos.x, pos.y));
                grid.set_front(pos, crate::Kind::AIR);
            }
            body.vel = DVec2::new(way.x.signum() * 4.0, 8.0);
            if way.x == 0.0 {
                body.vel.x = 0.0;
            }
            body.step(&grid, &set, 1.0 / 60.0, false);
        }
        dug.sort_unstable();
        (body, dug)
    }

    #[test]
    fn a_shaft_is_wide_enough_to_fall_down() {
        let rows = [
            "......", "......", "......", "######", "######", "######", "------",
        ];
        let (body, dug) = tunnel(&rows, 3.0, 3.0, DVec2::new(0.4, 3.0));
        assert_eq!(body.feet().y, 6.0);
        assert_eq!(dug, [(2, 3), (2, 4), (2, 5), (3, 3), (3, 4), (3, 5)]);
    }

    #[test]
    fn a_level_tunnel_keeps_its_floor() {
        let rows = [
            "########", "...#####", "...#####", "...#####", "########", "########",
        ];
        let (body, dug) = tunnel(&rows, 1.0, 4.0, DVec2::new(3.0, 0.9));
        assert_eq!(body.feet().y, 4.0);
        assert!(body.pos.x > 7.0, "{}", body.pos.x);
        assert_eq!(dug.len(), 15, "{dug:?}");
        assert!(dug.iter().all(|&(_, y)| (1..4).contains(&y)), "{dug:?}");
    }

    #[test]
    fn open_space_and_the_worlds_edge_have_nothing_to_dig() {
        let (set, grid) = (set(), world(&["....", "....", "....", "...."]));
        let body = Body::standing(DVec2::new(2.0, 3.0), DVec2::new(1.25, 2.4));
        for way in [DVec2::X * 9.0, DVec2::Y * 9.0, DVec2::ZERO, DVec2::NAN] {
            assert_eq!(in_the_way(&grid, &set, &body, way), None, "{way}");
        }
    }
}
