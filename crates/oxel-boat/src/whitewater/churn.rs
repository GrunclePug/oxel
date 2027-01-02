//! What one sees of the water: a square of fine cells with height, foam, flow
//! and the air below, for a renderer.
use crate::whitewater::{air::SIZE, block::Block, carry::AIR, cells::*, foam::*, race::Race};
use rayon::prelude::*;

/// Cells along a square.
pub const ACROSS: usize = 512;

/// Fine water around something that stirs it. It moves in whole cells and never
/// turns.
#[derive(Clone, Debug, Default)]
pub struct Churn {
    /// Its lowest cell along x and z, counted from the origin of the race.
    pub corner: [i64; 2],
    pub cell: f64,
    /// Height over the water around in m, share under foam, and that times how far
    /// the foam has come since it was born, along x and z in m. Along x first.
    pub top: Vec<[f32; 4]>,
    /// Speed of the surface along x and z, m/s, age of the foam, s, and the
    /// cross section of all bubbles below, per area of the surface.
    pub flow: Vec<[f32; 4]>,
}

impl Race {
    /// Draws the square around a place into `churn`. The foam has two of its cells to
    /// one of its own.
    pub fn draw(&self, middle: [f64; 2], churn: &mut Churn) {
        /// Cells of the square along the side of a tile.
        const TILE: usize = 2 * WIDE;
        let block = &self.water;
        churn.cell = block.width() / TILE as f64;
        churn.corner = middle.map(|v| (v / churn.cell).round() as i64 - ACROSS as i64 / 2);
        for all in [&mut churn.top, &mut churn.flow] {
            all.resize(ACROSS * ACROSS, [0.; 4]);
            all.par_chunks_mut(32 * ACROSS)
                .for_each(|rows| rows.fill([0.; 4]));
        }
        let corner = churn.corner;
        let (top, flow) = (&Shared::new(&mut churn.top), &Shared::new(&mut churn.flow));
        let foam_steps = &Steps::<{ WIDE + 2 }>::new(TILE, WIDE);
        let water_steps = &Steps::<{ SIDE + 2 }>::new(TILE, SIDE);
        each(&block.map.live, 15_000, |place| {
            let tile = block.map.at[place as usize].map(i64::from);
            let from: [i64; 2] = std::array::from_fn(|k| tile[k] * TILE as i64 - corner[k]);
            let inside = |k: usize| from[k].max(0)..(from[k] + TILE as i64).min(ACROSS as i64);
            let (rows, columns) = (inside(1), inside(0));
            if rows.is_empty() || columns.is_empty() {
                return;
            }
            // The tile with one cell more on each side.
            let near = &block.map.near[place as usize];
            let foam = around::<WIDE, { WIDE + 2 }>(near, |tile, i| block.foam[tile as usize][i]);
            let water = around::<SIDE, { SIDE + 2 }>(near, |tile, i| block.column(tile, i));
            for z in rows {
                let row = (z - from[1]) as usize;
                let (foam, water) = (foam_steps.row(&foam, row), water_steps.row(&water, row));
                // Every tile has cells of its own in the square.
                let at = z as usize * ACROSS + columns.start as usize;
                // SAFETY: live tiles have distinct grid coordinates so their clamped [rows x columns] rectangles in `0..ACROSS` are pairwise disjoint and in bounds.
                let (top, flow) = unsafe {
                    (
                        top.part(at, columns.clone().count()),
                        flow.part(at, columns.clone().count()),
                    )
                };
                for ((top, flow), x) in top.iter_mut().zip(flow).zip(columns.clone()) {
                    let x = (x - from[0]) as usize;
                    let (s, c) = (foam_steps.at(&foam, x), water_steps.at(&water, x));
                    let per = 1. / s[0].max(1e-6);
                    let share = cover(s[0]);
                    *top = [c[0], share, share * s[1] * per, share * s[2] * per];
                    *flow = [c[1], c[2], s[3] * per, c[3]];
                }
            }
        });
    }
}

/// `N` by `N` samples of a tile, by its place and their number there, and one more
/// on each side from those around it. Where none lies all is 0.
fn around<const N: usize, const M: usize>(
    near: &Near,
    of: impl Fn(u32, usize) -> [f32; 4],
) -> [[[f32; 4]; M]; M] {
    // Which of three tiles, and which sample there.
    let split = |v: usize| {
        if v == 0 {
            (0, N - 1)
        } else {
            (1 + (v - 1) / N, (v - 1) % N)
        }
    };
    std::array::from_fn(|z| {
        std::array::from_fn(|x| {
            let ((i, x), (k, z)) = (split(x), split(z));
            match near[k * 3 + i] {
                STILL => [0.; 4],
                tile => of(tile, z * N + x),
            }
        })
    })
}

impl Block {
    /// Height, flow along x and z, and how milky bubbles make it. The height fades
    /// towards the end and where nothing follows, so no step shows.
    fn column(&self, place: u32, i: usize) -> [f32; 4] {
        let own = first(place) + i;
        let [_, e, _, s] = beside(&self.map.near[place as usize], place, i);
        let y = TALL - 1;
        let sum = |j: usize| self.q[AIR + j][own].iter().sum::<f32>() * (1.5 / SIZE[j]) as f32;
        let [x, z] = [i % SIDE, i / SIDE].map(|v| (v as f32 + 0.5) / SIDE as f32);
        [
            self.height[own] * self.shares[place as usize].height(x, z),
            0.5 * (self.q[0][own][y] + self.q[0][e][y]),
            0.5 * (self.q[2][own][y] + self.q[2][s][y]),
            self.cell as f32 * (sum(0) + sum(1)),
        ]
    }
}

/// Where the cells of a square lie among `N` samples of a tile, of which the
/// first and the last stand outside. They are wider than the cells, so each cell
/// gets its share of the nearest three, and neither a step nor a bend shows where
/// one sample ends.
struct Steps<const N: usize>(Vec<(usize, [f32; 3])>);
impl<const N: usize> Steps<N> {
    fn new(across: usize, samples: usize) -> Self {
        let step = |i: usize| {
            let g = (i as f64 + 0.5) / across as f64 * samples as f64 - 0.5;
            let t = (g - g.round()) as f32;
            (
                g.round() as usize,
                [
                    0.5 * (0.5 - t).powi(2),
                    0.75 - t * t,
                    0.5 * (0.5 + t).powi(2),
                ],
            )
        };
        Self((0..across).map(step).collect())
    }
    #[inline(always)]
    fn row(&self, all: &[[[f32; 4]; N]; N], row: usize) -> [[f32; 4]; N] {
        let (i, w) = self.0[row];
        std::array::from_fn(|x| {
            std::array::from_fn(|k| {
                all[i][x][k] * w[0] + all[i + 1][x][k] * w[1] + all[i + 2][x][k] * w[2]
            })
        })
    }
    #[inline(always)]
    fn at(&self, row: &[[f32; 4]; N], x: usize) -> [f32; 4] {
        let (i, w) = self.0[x];
        std::array::from_fn(|k| row[i][k] * w[0] + row[i + 1][k] * w[1] + row[i + 2][k] * w[2])
    }
}
