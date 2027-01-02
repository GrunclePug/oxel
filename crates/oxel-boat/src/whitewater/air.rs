//! Air in the water: two sizes of bubbles that rise, break where the water is
//! rough, and come in where it is rough at the surface.
use crate::whitewater::{
    block::{Block, G},
    carry::AIR,
    cells::*,
};
use oxel_ground::foam::merges;
use rayon::prelude::*;
use std::ops::Range;

/// Diameters of the coarse and the fine bubbles, m. Nine tenths of the air of a
/// breaking wave are in bubbles above 2 mm (Deane and Stokes 2002). Behind a
/// propeller the water is so rough that nothing above half a millimetre stays
/// whole.
pub const SIZE: [f64; 2] = [0.004, 0.0005];
/// How fast they rise in lake water, m/s (Tomiyama and others 1998, for water
/// that is not clean).
pub const RISE: [f64; 2] = [0.235, 0.055];
/// Surface tension over density of water, m³/s².
const TENSION: f64 = 0.0728 / 1000.;
/// Eddies below a cell take the power `(EDDY · cell)² · strain³`
/// (Smagorinsky 1963, the constant of Lilly 1967 for free turbulence).
const EDDY: f64 = 0.17;
/// Share of that power which tears air into bubbles at the surface, for a
/// simulation that sees the large eddies, and the least power that does
/// (Derakhti and Kirby 2014, on breaking waves).
const TEARS: f64 = 0.36;
const LEAST: f64 = 0.01;
/// Share of the lost power that at most goes into pulling air down against its
/// lift (Lamarre and Melville 1991, on breaking waves: 0.3 to 0.5). Without
/// this limit a coarse cell gets back more than its water has lost, because air
/// in it counts as lying half a cell deep, and the water stirs itself for ever.
/// What is too much comes up again at once.
const SINKS: f64 = 0.4;
/// Volume over surface of all bubbles that a breaking wave makes, m, and the
/// share of their air in those below 1.4 mm. Both follow from the sizes that
/// Deane and Stokes counted.
const DEEP: f64 = 0.87e-3;
const FINE: f32 = 0.03;

/// Largest bubble that stays whole, m, by the power in W/kg (Hinze 1955).
fn whole(power: f64) -> f64 {
    0.725 * TENSION.powf(0.6) * power.max(1e-9).powf(-0.4)
}
/// Share of the air that ends as fine bubbles in water this rough, between the
/// two sizes by the logarithm of the largest that stays whole, and how often a
/// coarse one breaks, 1/s (Martínez-Bazán and others 1999).
fn broken(power: f64) -> [f64; 2] {
    let [coarse, fine] = SIZE;
    let share = (coarse / whole(power)).ln() / (coarse / fine).ln();
    let pull = 8.2 * (power * coarse).powf(2. / 3.) - 12. * TENSION / coarse;
    [share.clamp(0., 1.), 0.25 * pull.max(0.).sqrt() / coarse]
}
/// Both by the logarithm of the power, from 1/16 to 4096 W/kg, and how often fine
/// bubbles merge again, 1/s for each share of the volume that is theirs. Where an engine
/// lets its gas out they lie so close that most of it comes up in large bubbles,
/// however rough the water is, and only a thin milk stays.
struct Table([[f32; 3]; 17]);
impl Table {
    fn new() -> Self {
        Self(std::array::from_fn(|i| {
            let power = (i as f64 - 4.).exp2();
            let [share, often] = broken(power);
            [share, often, merges(SIZE[1]) * power.cbrt()].map(|v| v as f32)
        }))
    }
    fn at(&self, power: f32) -> [f32; 3] {
        let x = (power.max(1e-9).log2() + 4.).clamp(0., 15.999);
        let (i, t) = (x as usize, x.fract());
        std::array::from_fn(|k| self.0[i][k] * (1. - t) + self.0[i + 1][k] * t)
    }
}

/// Share of gas above which bubbles have no water left between them, so that
/// what is more moves on into the cell above at once.
const FULL: f32 = 0.7;

/// Takes out of a cell what it holds of both sizes beyond [`FULL`].
fn excess(a: &mut Col, b: &mut Col, y: usize) -> [f32; 2] {
    let all = a[y] + b[y];
    if all <= FULL {
        return [0.; 2];
    }
    let more = 1. - FULL / all;
    let out = [a[y] * more, b[y] * more];
    a[y] -= out[0];
    b[y] -= out[1];
    out
}
/// Air in the cells above `water`, which a body fills now, goes to those below it,
/// from the highest down as far as each has room. What finds none comes out
/// beside the body.
fn sink(a: &mut Col, b: &mut Col, water: Range<usize>, out: &mut [f32; 2], cell: f32) {
    let mut over = [&mut *a, &mut *b].map(|q| {
        let sum = q[water.end..].iter().sum::<f32>();
        q[water.end..].fill(0.);
        sum
    });
    for y in water.rev() {
        a[y] += over[0];
        b[y] += over[1];
        over = excess(a, b, y);
    }
    out[0] += over[0] * cell;
    out[1] += over[1] * cell;
}

impl Block {
    /// Bubbles rise against the water by `dt` seconds. Those that reach the surface
    /// become foam. Gas that has no room any more moves up into the next cell, and
    /// what is left makes the water around it lighter. Then what passes a closed face
    /// stops, since all of this and that stay within a tile.
    pub(crate) fn lift_air(&mut self, dt: f64) {
        let (cell, g, low) = (self.cell as f32, (G * dt * 0.5) as f32, self.low);
        // Out of the end of the step, so that any step is stable.
        let climbs = RISE.map(|speed| (speed * dt / self.cell) as f32);
        let (out, height) = (
            &Shared::new(&mut self.surfaced),
            &Shared::new(&mut self.height),
        );
        let (level, bed) = (&self.press.levels[0], &Shared::new(&mut self.bed));
        let (floor, roof) = (&self.floor, &self.roof);
        let body = &Shared::new(&mut self.body);
        let near = &self.map.near;
        let [u, v, w, a, b] = &mut self.q;
        let (speeds, air) = (
            &[u, v, w].map(|q| Shared::new(q)),
            &[Shared::new(a), Shared::new(b)],
        );
        each(&self.map.live, 3_000, |place| {
            let from = first(place);
            // SAFETY: each live tile has a distinct `place < map.at.len()`, so `[from..from + ROOM]` and `[from..from + AREA]` are disjoint across threads and in bounds.
            let ([u, v, w], [a, b]) = unsafe {
                (
                    speeds.each_ref().map(|q| q.part(from, ROOM)),
                    air.each_ref().map(|q| q.part(from, AREA)),
                )
            };
            // SAFETY: distinct `place` yields disjoint in-bounds `[from..from + AREA]` slices in `surfaced` and `height`.
            let (out, height) = unsafe { (out.part(from, AREA), height.part(from, AREA)) };
            for i in 0..AREA {
                let (v, a, b, out, height) =
                    (&mut v[i], &mut a[i], &mut b[i], &mut out[i], &mut height[i]);
                // Below a body nothing comes out.
                let high = usize::from(roof[from + i]);
                let deep = low.max(floor[from + i].into()).min(high);
                if high < TALL {
                    sink(a, b, deep..high, out, cell);
                }
                for (k, q) in [&mut *a, &mut *b].into_iter().enumerate() {
                    if q[low..].iter().all(|a| *a < 1e-7) {
                        continue;
                    }
                    let c = climbs[k];
                    let inverse = 1. / (1. + c);
                    let mut below = 0.;
                    for a in &mut q[low..high] {
                        *a = (*a + below) * inverse;
                        below = *a * c;
                    }
                    if high < TALL {
                        if high > low {
                            q[high - 1] += below;
                        }
                        continue;
                    }
                    out[k] += below * cell;
                    // It no longer lifts the water over it.
                    *height -= below * cell;
                }
                for y in low..high {
                    let up = excess(a, b, y);
                    if up == [0.; 2] {
                        continue;
                    }
                    if y + 1 < high {
                        a[y + 1] += up[0];
                        b[y + 1] += up[1];
                    } else if high < TALL {
                        // It finds no way out here and fills the cells from above.
                        a[y] += up[0];
                        b[y] += up[1];
                        sink(a, b, deep..high, out, cell);
                    } else {
                        out[0] += up[0] * cell;
                        out[1] += up[1] * cell;
                        *height -= (up[0] + up[1]) * cell;
                    }
                }
                for y in low + 1..TALL {
                    v[y] += g * (a[y] + b[y] + a[y - 1] + b[y - 1]);
                }
            }
            if level.plain[place as usize] {
                // Only the bed is closed.
                v[..AREA].iter_mut().for_each(|v| v[low] = 0.);
                return;
            }
            // SAFETY: distinct `place < map.at.len()` yields disjoint in-bounds slots in `bed` and `body`.
            let (bed, body) = unsafe {
                (
                    &mut bed.part(place as usize, 1)[0],
                    &mut body.part(place as usize, 1)[0],
                )
            };
            for ((k, open), q) in level.open.iter().enumerate().zip([u, v, w]) {
                for (i, q) in q.iter_mut().enumerate() {
                    let open = &open[(from + i) * TALL..][..TALL];
                    if i < AREA {
                        // What a body holds back begins at its lowest cell.
                        let [west, _, north, _] = beside(&near[place as usize], place, i);
                        let own = roof[from + i];
                        let split = usize::from(match k {
                            0 => own.min(roof[west]),
                            1 => own,
                            _ => own.min(roof[north]),
                        })
                        .max(low);
                        let lost =
                            |ys: Range<usize>| ys.map(|y| q[y] * (1. - open[y])).sum::<f32>();
                        body[k] += lost(split..TALL);
                        if k != 1 {
                            bed[k / 2] += lost(low..split);
                        }
                    }
                    for y in low..TALL {
                        q[y] *= open[y];
                    }
                }
            }
        });
    }
    /// What rough water does to air in `dt` seconds. Gives the roughness of the
    /// highest cells in W/kg.
    pub(crate) fn tear(&mut self, dt: f64) {
        let table = &Table::new();
        let (near, lowest, roof) = (&self.map.near, self.low, &self.roof);
        let (inverse, dt32) = (1. / self.cell as f32, dt as f32);
        let eddy = (EDDY * self.cell).powi(2) as f32;
        let enter = (TEARS / TENSION * DEEP * dt) as f32;
        let stays = (SINKS / (G * 0.5 * self.cell) * dt) as f32;
        let cell = self.cell;
        let [u, v, w, coarse, fine] = &mut self.q;
        let (u, v, w) = (&u[..], &v[..], &w[..]);
        let (coarse, fine) = (&Shared::new(coarse), &Shared::new(fine));
        let (rough, height) = (
            &Shared::new(&mut self.rough),
            &Shared::new(&mut self.height),
        );
        let mut taken = vec![0.; self.map.live.len()];
        {
            let taken = &Shared::new(&mut taken);
            let live = &self.map.live;
            (0..live.len())
                .into_par_iter()
                .with_min_len(least(6_000))
                .for_each(|n| {
                    let place = live[n];
                    let from = first(place);
                    let near = &near[place as usize];
                    // SAFETY: `live[n]` gives a distinct `place < map.at.len()` per `n`, so `[from..from + AREA]` is disjoint across threads and in bounds.
                    let (coarse, fine) =
                        unsafe { (coarse.part(from, AREA), fine.part(from, AREA)) };
                    // SAFETY: distinct `place` yields disjoint in-bounds `[from..from + AREA]` slices in `rough` and `height`.
                    let (rough, height) =
                        unsafe { (rough.part(from, AREA), height.part(from, AREA)) };
                    let mut sum = 0.;
                    for i in 0..AREA {
                        let own = from + i;
                        let [west, east, north, south] = beside(near, place, i);
                        let any = coarse[i]
                            .iter()
                            .zip(fine[i].iter())
                            .any(|(a, b)| a + b > 1e-6);
                        // Below a body there is no surface that could take air in.
                        let bare = usize::from(roof[own]) == TALL;
                        // Without air only the highest cell matters.
                        let low = if any { lowest } else { TALL - 1 };
                        for y in low..TALL {
                            let (under, over) = (y.max(lowest + 1) - 1, (y + 1).min(TALL - 1));
                            let up = if y + 1 < TALL { v[own][y + 1] } else { 0. };
                            let d = |a: f32, b: f32| (a - b) * inverse;
                            let (xx, yy, zz) = (
                                d(u[east][y], u[own][y]),
                                d(up, v[own][y]),
                                d(w[south][y], w[own][y]),
                            );
                            let h = |a: f32, b: f32| (a - b) * inverse * 0.5;
                            let xy = h(u[own][over], u[own][under]) + h(v[east][y], v[west][y]);
                            let yz = h(w[own][over], w[own][under]) + h(v[south][y], v[north][y]);
                            let xz = h(u[south][y], u[north][y]) + h(w[east][y], w[west][y]);
                            let square =
                                2. * (xx * xx + yy * yy + zz * zz) + xy * xy + yz * yz + xz * xz;
                            let power = eddy * square * square.sqrt();
                            let (a, b) = (coarse[i][y], fine[i][y]);
                            if a + b > 1e-6 {
                                let [share, often, meets] = table.at(power);
                                let more =
                                    (share * (a + b) - b).max(0.) * (1. - (-often * dt32).exp());
                                let more = more.min(a);
                                // Two of them have to meet, so few last long.
                                let all = b + more;
                                // The table ends at 1/16 W/kg, and water at rest at 0.
                                let calm = (16. * power).min(1.).cbrt();
                                let met = calm * meets * all * dt32;
                                let more = more - all * met / (1. + met);
                                coarse[i][y] -= more;
                                fine[i][y] += more;
                            }
                            if y + 1 == TALL {
                                rough[i] = if bare { power } else { 0. };
                                if bare && power > LEAST as f32 {
                                    // No more than fits between the water.
                                    let room = (0.5 - a - b).max(0.);
                                    let new = (enter.min(stays) * power).min(room);
                                    coarse[i][y] += new * (1. - FINE);
                                    fine[i][y] += new * FINE;
                                    // It lifts the surface until it is out again.
                                    height[i] += new * cell as f32;
                                    sum += f64::from(new);
                                }
                            }
                        }
                    }
                    // SAFETY: each parallel iteration owns a distinct index `n < taken.len()`.
                    unsafe { taken.part(n, 1)[0] = sum };
                });
        }
        self.books.torn += taken.iter().sum::<f64>() * cell.powi(3);
    }
    /// Air under water, m³, coarse and fine.
    pub fn air(&self) -> [f64; 2] {
        let volume = self.cell.powi(3);
        std::array::from_fn(|k| {
            let of = |&p: &u32| {
                let from = first(p);
                self.q[AIR + k][from..from + AREA]
                    .iter()
                    .flat_map(|c| c.0)
                    .map(f64::from)
                    .sum::<f64>()
            };
            self.map.live.iter().map(of).sum::<f64>() * volume
        })
    }
}
