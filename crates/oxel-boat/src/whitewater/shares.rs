//! What a tile still keeps of its water, on its way to the end and where it has no
//! neighbour. The rest belongs to whoever keeps the water around.
use crate::whitewater::cells::{Near, STILL};

/// Squares along the side of a tile in which it hands on, as wide as a cell of the
/// ground.
pub(crate) const SQUARES: usize = 4;
/// What came to an end in one of them: layers of foam, and those times their way.
pub(crate) type Handed = [[f32; 3]; SQUARES * SQUARES];

/// From 0 to 1 without a bend at either end.
pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Nine places of a tile: its corners, the middles of its sides and its own, along
/// x first. Tiles that share a side agree on it.
type Places = [f32; 9];
/// Between them, for `x` and `z` from 0 to 1.
#[inline(always)]
pub(crate) fn between(places: &Places, x: f32, z: f32) -> f32 {
    let (x, z) = ((2. * x).clamp(0., 2.), (2. * z).clamp(0., 2.));
    let (i, k) = ((x as usize).min(1), (z as usize).min(1));
    let (x, z) = (x - i as f32, z - k as f32);
    let at = |i: usize, k: usize| places[k * 3 + i];
    (at(i, k) * (1. - x) + at(i + 1, k) * x) * (1. - z)
        + (at(i, k + 1) * (1. - x) + at(i + 1, k + 1) * x) * z
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shares {
    /// 0 where a tile around the place is missing, and on its way there where one
    /// is about to end because it is calm.
    there: Places,
    /// What the way to the end has left.
    pub stays: Places,
}
impl Shares {
    pub const ALL: Self = Self {
        there: [1.; 9],
        stays: [1.; 9],
    };
    pub const NONE: Self = Self {
        there: [0.; 9],
        stays: [0.; 9],
    };
    /// `now` tells of each tile by its place how much it is there, and what its way
    /// to the end has left. A place between tiles goes by the least of them.
    pub fn new(near: &Near, now: &[[f32; 2]]) -> Self {
        let of = |tile: u32| {
            if tile == STILL {
                [0., 1.]
            } else {
                now[tile as usize]
            }
        };
        let places: [[f32; 2]; 9] = std::array::from_fn(|n| {
            let (x, z) = (n % 3, n / 3);
            let around = [z * 3 + x, z * 3 + 1, 3 + x, 4].map(|k| of(near[k]));
            std::array::from_fn(|k| {
                around
                    .iter()
                    .fold(1., |least: f32, tile| least.min(tile[k]))
            })
        });
        Self {
            there: places.map(|p| p[0]),
            stays: places.map(|p| p[1]),
        }
    }
    /// Of foam and air. They go over within the last hand's breadth before a rim.
    #[inline(always)]
    pub fn matter(&self, x: f32, z: f32) -> f32 {
        (4. * between(&self.there, x, z)).min(1.) * between(&self.stays, x, z)
    }
    /// Of the height over the water around.
    #[inline(always)]
    pub fn height(&self, x: f32, z: f32) -> f32 {
        ease(between(&self.there, x, z)) * between(&self.stays, x, z)
    }
}
