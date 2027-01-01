//! Foam on the surface, in cells half as wide as those of the water. The flow
//! at the surface carries it: where water comes up it is torn apart, where it
//! goes down it gathers, and that makes the lace.
use crate::whitewater::{
    air::SIZE,
    block::Block,
    cells::*,
    shares::{SQUARES, Shares},
};
pub use oxel_ground::foam::cover;
use oxel_ground::foam::{Bursting, LAYER};

pub const FINER: usize = 2;
/// Cells along the side of a tile, and in it.
pub const WIDE: usize = SIDE * FINER;
pub const MANY: usize = WIDE * WIDE;
/// Layers of bubbles, and times that: how far the foam has come along x and z
/// since it was born in m, and its age in s.
pub type Spot = [f32; 4];
pub type Sheet = [Spot; MANY];
/// Where no tile is.
static BARE: Sheet = [[0.; 4]; MANY];

impl Block {
    /// Carries the foam along, lets it age and adds what came up. Foam that comes to
    /// where the tile keeps less of it stays there for whoever keeps the water around.
    pub(crate) fn drift(&mut self, dt: f64) {
        let (near, cell) = (&self.map.near, self.cell as f32);
        let bursting = Bursting::new(dt);
        let layers = SIZE.map(|d| (1. / (LAYER * d)) as f32);
        let foam = &self.foam;
        let came = |&p: &u32| {
            self.surfaced[first(p)..][..AREA]
                .iter()
                .map(|a| f64::from(a[0] + a[1]))
                .sum::<f64>()
        };
        self.books.surfaced += self.map.live.iter().map(came).sum::<f64>() * self.cell.powi(2);
        let (out, up) = (
            &Shared::new(&mut self.foam_out),
            &Shared::new(&mut self.surfaced),
        );
        let (shares, handed) = (&self.shares, &Shared::new(&mut self.handed));
        let dt = dt as f32;
        each(&self.map.live, 15_000, |place| {
            let near = &near[place as usize];
            let from = first(place);
            // SAFETY: each live tile has a distinct `place < map.at.len()`, giving disjoint in-bounds slices in `foam_out`, `surfaced`, and `handed`.
            let out = unsafe { &mut out.part(place as usize, 1)[0] };
            // SAFETY: distinct `place` yields disjoint `[from..from + AREA]` slices within `surfaced`.
            let up = unsafe { up.part(from, AREA) };
            // SAFETY: distinct `place` yields disjoint `[place..place + 1]` slots within `handed`.
            let handed = unsafe { &mut handed.part(place as usize, 1)[0] };
            let share = &shares[place as usize];
            let whole = *share == Shares::ALL;
            // The own tile and its neighbours as one square of cells.
            let sheets: [&Sheet; 9] = std::array::from_fn(|k| match near[k] {
                STILL => &BARE,
                tile => &foam[tile as usize],
            });
            let spot = |x: i32, z: i32| -> &Spot {
                let wide = WIDE as i32;
                let t = (z.div_euclid(wide) + 1) * 3 + x.div_euclid(wide) + 1;
                &sheets[t as usize][(z.rem_euclid(wide) * wide + x.rem_euclid(wide)) as usize]
            };
            // Outside, the water goes on as fast as at the rim.
            let top = |axis: usize, x: i32, z: i32| -> f32 {
                let side = SIDE as i32;
                let t = (z.div_euclid(side) + 1) * 3 + x.div_euclid(side) + 1;
                let [cx, cz] = [x, z].map(|v| v.clamp(0, side - 1) as usize);
                let column = match near[t as usize] {
                    STILL if axis == 0 && x >= side && near[EAST] == STILL => from + AREA + cz,
                    STILL if axis == 2 && z >= side && near[SOUTH] == STILL => {
                        from + AREA + SIDE + cx
                    }
                    STILL => from + cz * SIDE + cx,
                    tile => first(tile) + (z.rem_euclid(side) * side + x.rem_euclid(side)) as usize,
                };
                self.q[axis][column][TALL - 1]
            };
            // Speeds at the surface of the tile and one column around it.
            const N: usize = SIDE + 3;
            let mut speed = [[[0f32; 2]; N]; N];
            for (z, row) in speed.iter_mut().enumerate() {
                for (x, s) in row.iter_mut().enumerate() {
                    *s = [
                        top(0, x as i32 - 1, z as i32 - 1),
                        top(2, x as i32 - 1, z as i32 - 1),
                    ];
                }
            }
            let quiet = speed.iter().flatten().flatten().all(|v| v.abs() < 1e-3);
            let empty = sheets.iter().all(|t| t.iter().all(|s| s[0] < 1e-5));
            for z in 0..WIDE {
                for x in 0..WIDE {
                    let i = (z / FINER) * SIDE + x / FINER;
                    let new = up[i][0] * layers[0] + up[i][1] * layers[1];
                    let mut sum = [0f32; 4];
                    // Middle of the cell in columns, from the corner of the tile.
                    let (px, pz) = (
                        (x as f32 + 0.5) / FINER as f32,
                        (z as f32 + 0.5) / FINER as f32,
                    );
                    let keeps = |px: f32, pz: f32| {
                        if whole {
                            1.
                        } else {
                            share.matter(px / SIDE as f32, pz / SIDE as f32)
                        }
                    };
                    let (here, handed) = (
                        keeps(px, pz),
                        &mut handed[z * SQUARES / WIDE * SQUARES + x * SQUARES / WIDE],
                    );
                    if !empty {
                        let at = |k: usize, px: f32, pz: f32| -> f32 {
                            let (gx, gz) = if k == 0 {
                                (px, pz - 0.5)
                            } else {
                                (px - 0.5, pz)
                            };
                            let (gx, gz) = (
                                (gx + 1.).clamp(0., N as f32 - 1.001),
                                (gz + 1.).clamp(0., N as f32 - 1.001),
                            );
                            let (i, j) = (gx as usize, gz as usize);
                            let (a, b) = (gx - i as f32, gz - j as f32);
                            let s = |i: usize, j: usize| speed[j][i][k];
                            (s(i, j) * (1. - a) + s(i + 1, j) * a) * (1. - b)
                                + (s(i, j + 1) * (1. - a) + s(i + 1, j + 1) * a) * b
                        };
                        let (cx, cz) = (x / FINER + 1, z / FINER + 1);
                        let (v, spread) = if quiet {
                            ([0.; 2], 0.)
                        } else {
                            let k = 0.5 * dt / cell;
                            let mid = [at(0, px, pz), at(1, px, pz)];
                            let v = [
                                at(0, px - k * mid[0], pz - k * mid[1]),
                                at(1, px - k * mid[0], pz - k * mid[1]),
                            ];
                            let spread = speed[cz][cx + 1][0] - speed[cz][cx][0]
                                + speed[cz + 1][cx][1]
                                - speed[cz][cx][1];
                            (v, spread * dt / cell)
                        };
                        let most = WIDE as f32 - 2.;
                        let back = |p: usize, v: f32| {
                            p as f32 - (v * dt * FINER as f32 / cell).clamp(-most, most)
                        };
                        let (bx, bz) = (back(x, v[0]), back(z, v[1]));
                        let (fx, fz) = (bx.floor(), bz.floor());
                        let (wx, wz) = (cubic(bx - fx), cubic(bz - fz));
                        let (mut least, mut most) = ([f32::MAX; 4], [f32::MIN; 4]);
                        for (j, wz) in wz.into_iter().enumerate() {
                            for (i, wx) in wx.into_iter().enumerate() {
                                let s = spot(fx as i32 + i as i32 - 1, fz as i32 + j as i32 - 1);
                                let inner = (1..3).contains(&i) && (1..3).contains(&j);
                                for k in 0..4 {
                                    sum[k] += wx * wz * s[k];
                                    if inner {
                                        (least[k], most[k]) =
                                            (least[k].min(s[k]), most[k].max(s[k]));
                                    }
                                }
                            }
                        }
                        sum = std::array::from_fn(|k| sum[k].clamp(least[k], most[k]));
                        let keep = bursting.left(sum[0]) * (1. - spread).clamp(0.5, 1.5);
                        sum = sum.map(|s| s * keep);
                        sum[1] += sum[0] * v[0] * dt;
                        sum[2] += sum[0] * v[1] * dt;
                        sum[3] += sum[0] * dt;
                        if !whole {
                            let before = keeps(px - v[0] * dt / cell, pz - v[1] * dt / cell);
                            let keep = (here / before.max(1e-6)).min(1.);
                            handed
                                .iter_mut()
                                .zip(sum)
                                .for_each(|(h, s)| *h += s * (1. - keep));
                            sum = sum.map(|s| s * keep);
                        }
                    }
                    sum[0] += new * here;
                    handed[0] += new * (1. - here);
                    out[z * WIDE + x] = sum;
                }
            }
            up.fill([0.; 2]);
        });
        std::mem::swap(&mut self.foam, &mut self.foam_out);
    }
}

/// Weights of four points for a place between the middle two (Catmull and Rom).
fn cubic(t: f32) -> [f32; 4] {
    let (a, b) = (t * t, t * t * t);
    [
        0.5 * (-t + 2. * a - b),
        0.5 * (2. - 5. * a + 3. * b),
        0.5 * (t + 4. * a - 3. * b),
        0.5 * (b - a),
    ]
}
