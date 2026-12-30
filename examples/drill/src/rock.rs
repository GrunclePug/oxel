//! What the block is made of. Rock is computed from its address, and only
//! cubes that somebody drilled into are kept.
use std::{collections::BTreeMap, sync::Arc};

pub type Cell = [i128; 3];
/// Cells along the edge of a cube.
pub const N: i128 = 16;
/// Edge of the smallest cell in metres.
pub const PITCH: f64 = 0.25;
/// Edge of the smallest cube in metres.
pub const CUBE: f64 = N as f64 * PITCH;
const CELLS: usize = (N * N * N) as usize;

pub type Brick = [u8; CELLS];
pub type Edits = BTreeMap<Cell, Arc<Brick>>;

fn hash([x, y, z]: [i64; 3]) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64)
            .wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            .rotate_left(21)
        ^ (z as u64)
            .wrapping_mul(0x1656_67B1_9E37_79F9)
            .rotate_left(42);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 40) as f32 / (1 << 24) as f32
}

/// Smooth noise in 0..1 with one independent value every `1 << bits` cells.
fn noise(c: [i64; 3], bits: u32) -> f32 {
    let size = 1_i64 << bits;
    let low = c.map(|v| v >> bits);
    let [x, y, z] = c.map(|v| {
        let t = (v & (size - 1)) as f32 / size as f32;
        t * t * (3. - 2. * t)
    });
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let at = |i: i64, j: i64, k: i64| {
        hash([
            low[0].wrapping_add(i),
            low[1].wrapping_add(j),
            low[2].wrapping_add(k),
        ])
    };
    let row = |j, k| mix(at(0, j, k), at(1, j, k), x);
    mix(
        mix(row(0, 0), row(1, 0), y),
        mix(row(0, 1), row(1, 1), y),
        z,
    )
}

/// Material of an untouched cell, zero above the ground.
pub fn rock(cell: Cell) -> u8 {
    let [i, j, h] = cell;
    if h >= 0 {
        return 0;
    }
    // The pattern repeats after 2^64 cells, about 500 light years.
    let c = [i as i64, j as i64, h as i64];
    if h >= -2 {
        return if 0.7 * noise([c[0], c[1], 0], 10) + 0.3 * noise([c[0], c[1], 1], 7) > 0.62 {
            2
        } else {
            1
        };
    }
    if h >= -14 {
        return 2;
    }
    if noise(c, 4) > 0.8 && noise([c[2], c[0], c[1]], 3) > 0.55 {
        return 7 + (hash([c[0] >> 6, c[1] >> 6, c[2] >> 6]) * 3.) as u8;
    }
    let bent = c[2] as f32 + 26. * noise([c[0], c[1], c[2] >> 2], 6);
    3 + ((bent / 22.).floor() as i64).rem_euclid(4) as u8
}

pub fn index([i, j, h]: [i128; 3]) -> usize {
    (i + N * (j + N * h)) as usize
}
pub fn cube_of(cell: Cell) -> Cell {
    cell.map(|v| v.div_euclid(N))
}

pub fn at(edits: &Edits, cell: Cell) -> u8 {
    match edits.get(&cube_of(cell)) {
        Some(brick) => brick[index(cell.map(|v| v.rem_euclid(N)))],
        None => rock(cell),
    }
}

/// The cell under a point given in metres from the low corner of `cube`.
pub fn cell(cube: Cell, at: [f64; 3]) -> Cell {
    std::array::from_fn(|k| cube[k] * N + (at[k] / PITCH).floor() as i128)
}

/// Take a ball out of the rock. Returns the cubes it changed, as they are now.
pub fn drill(edits: &mut Edits, cube: Cell, at: [f64; 3], radius: f64) -> Vec<(Cell, Arc<Brick>)> {
    let low = cube_of(cell(cube, at.map(|v| v - radius)));
    let high = cube_of(cell(cube, at.map(|v| v + radius)));
    let mut changed = vec![];
    for k in low[2]..=high[2] {
        for j in low[1]..=high[1] {
            for i in low[0]..=high[0] {
                let here = [i, j, k];
                let centre: [f64; 3] =
                    std::array::from_fn(|a| at[a] / PITCH - ((here[a] - cube[a]) * N) as f64 - 0.5);
                let hits: Vec<Cell> = cells()
                    .filter(|c| {
                        let d: f64 = (0..3).map(|a| square(c[a] as f64 - centre[a])).sum();
                        d < square(radius / PITCH)
                    })
                    .filter(|c| at_cube(edits, here, *c) != 0)
                    .collect();
                if hits.is_empty() {
                    continue;
                }
                let brick = edits.entry(here).or_insert_with(|| {
                    let mut brick = [0; CELLS];
                    for c in cells() {
                        brick[index(c)] = rock(std::array::from_fn(|a| here[a] * N + c[a]));
                    }
                    Arc::new(brick)
                });
                let cells = Arc::make_mut(brick);
                for c in hits {
                    cells[index(c)] = 0;
                }
                changed.push((here, brick.clone()));
            }
        }
    }
    changed
}

fn square(v: f64) -> f64 {
    v * v
}

fn at_cube(edits: &Edits, cube: Cell, c: Cell) -> u8 {
    at(edits, std::array::from_fn(|a| cube[a] * N + c[a]))
}

pub fn cells() -> impl Iterator<Item = Cell> {
    (0..N).flat_map(|h| (0..N).flat_map(move |j| (0..N).map(move |i| [i, j, h])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_over_a_corner_changes_eight_cubes_and_nothing_else() {
        let far = 1 << 100;
        let mut edits = Edits::new();
        let changed = drill(&mut edits, [far, far, -9], [0., 0., 0.], 1.);
        assert_eq!(changed.len(), 8);
        assert_eq!(edits.len(), 8);
        let corner = [far * N, far * N, -9 * N];
        assert_eq!(at(&edits, corner), 0);
        let outside = [corner[0] + 5, corner[1], corner[2]];
        assert_eq!(at(&edits, outside), rock(outside));
        assert!(drill(&mut edits, [far, far, -9], [0., 0., 0.], 1.).is_empty());
    }
}
