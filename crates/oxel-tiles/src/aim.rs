use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Where the player points, as an offset from their body in sixteenths of a tile.
///
/// The window sends pointer movement as whole look counts and the game adds
/// them up here, so aiming records and replays like any other input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aim {
    /// Sixteenths of a tile to the right.
    pub x: i32,
    /// Sixteenths of a tile down.
    pub y: i32,
}

impl Aim {
    /// Counts per tile.
    pub const UNITS: f64 = 16.0;

    /// The aim nearest to `offset`, in tiles.
    pub fn from_offset(offset: DVec2) -> Self {
        let units = (offset * Self::UNITS).round();
        // Float to integer casts saturate, so a wild pointer can't wrap.
        Self {
            x: units.x as i32,
            y: units.y as i32,
        }
    }

    /// Adds one tick's look counts (`InputFrame::look`).
    pub fn turn(&mut self, look: [i32; 2]) {
        self.x = self.x.saturating_add(look[0]);
        self.y = self.y.saturating_add(look[1]);
    }

    /// The offset from the body, in tiles.
    pub fn offset(self) -> DVec2 {
        DVec2::new(f64::from(self.x), f64::from(self.y)) / Self::UNITS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_counts_reach_the_wanted_aim() {
        let want = Aim::from_offset(DVec2::new(3.5, -2.25));
        let mut aim = Aim { x: 9, y: -4 };
        aim.turn([want.x - aim.x, want.y - aim.y]);
        assert_eq!(aim, want);
        assert_eq!(aim.offset(), DVec2::new(3.5, -2.25));
    }
}
