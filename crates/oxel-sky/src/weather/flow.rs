//! Movement of the air: hydrostatic primitive equations in sigma layers
//! (Phillips 1957) with potential temperature as the state, the layer means of
//! Arakawa and Suarez 1983, and finite volumes on the cells of the grid. The
//! wind is a vector in space along the ground, so no metric terms appear.
//! Advection is third order and upwind biased, in three-stage Runge-Kutta
//! steps (Wicker and Skamarock 2002).
use super::climate::Facts;
use super::grid::{Grid, V3};
use super::lanes::lanes;
use rayon::prelude::*;
use std::array::from_fn;

/// Reference pressure of the potential temperature, Pa.
pub const P0: f64 = 1e5;
/// Columns that one task takes at a time.
pub const CHUNK: usize = 128;

lanes! {
    /// What a column of air stores. Layer 0 is the highest.
    Air, Airs<L> {
        /// Pressure at the surface, Pa.
        ps: f64,
        /// Potential temperature, K.
        theta: [f64; L],
        /// Wind along the ground as a vector in space, m/s.
        wind: [[f64; L]; 3],
        /// Vapour, kg per kg of air.
        vapour: [f64; L],
    }
}

/// Layers as shares of the surface pressure.
pub struct Levels<const L: usize> {
    pub base: [f64; L],
    pub thick: [f64; L],
    pub per_thick: [f64; L],
    /// Where the temperature of the layer applies.
    pub mid: [f64; L],
    /// `mid` and `base` to the power of gas / heat.
    pub exner: [f64; L],
    pub base_exner: [f64; L],
    /// Potential temperature of the standard atmosphere as a share.
    standard: [f64; L],
}

impl<const L: usize> Levels<L> {
    /// Layers down to these shares of the surface pressure, the highest first.
    pub fn new(facts: &Facts, base: [f64; L]) -> Self {
        let kappa = facts.kappa();
        let edge = |k: usize| if k == 0 { 0. } else { base[k - 1] };
        let thick = from_fn(|k| edge(k + 1) - edge(k));
        let exner = from_fn(|k| {
            (edge(k + 1).powf(kappa + 1.) - edge(k).powf(kappa + 1.))
                / ((kappa + 1.) * (edge(k + 1) - edge(k)))
        });
        Self {
            base,
            thick,
            per_thick: thick.map(|t: f64| 1. / t),
            mid: exner.map(|e: f64| e.powf(1. / kappa)),
            exner,
            base_exner: base.map(|b: f64| b.powf(kappa)),
            standard: exner.map(|e| e.powf(STANDARD[1] - 1.)),
        }
    }

    /// Height of each layer times gravity, above the ground.
    pub fn heights(&self, heat: f64, exner: f64, theta: &[f64; L]) -> [f64; L] {
        let mut phi = [0.; L];
        let mut below = heat * exner * theta[L - 1] * (1. - self.exner[L - 1]);
        phi[L - 1] = below;
        for k in (0..L - 1).rev() {
            below += heat
                * exner
                * (theta[k + 1] * (self.exner[k + 1] - self.base_exner[k])
                    + theta[k] * (self.base_exner[k] - self.exner[k]));
            phi[k] = below;
        }
        phi
    }
}

lanes! {
    /// What crosses an edge: air, Pa m2/s, and what it carries.
    Flux, Fluxes<L>, #[expect(dead_code, reason = "an edge is only written, a lane at a time")] {
        air: [f64; L],
        theta: [f64; L],
        wind: [[f64; L]; 3],
        vapour: [f64; L],
    }
}

impl<const L: usize> Flux<L> {
    const NONE: Self = Self {
        air: [0.; L],
        theta: [0.; L],
        wind: [[0.; L]; 3],
        vapour: [0.; L],
    };
}

lanes! {
    /// What neighbours need to know of a column to find the push of the pressure.
    /// On a slope two large terms cancel, and with few layers not well enough. So
    /// both are measured against a standard atmosphere, for which they cancel
    /// exactly: temperature = `STANDARD[0]` * exner to the power of `STANDARD[1]`.
    View, Views<L>, #[expect(dead_code, reason = "nobody reads a view back, or its numbers in a row")] {
        /// Surface pressure to the power of gas / heat.
        exner: f64,
        /// Potential temperature, and height times gravity, beyond the standard.
        theta: [f64; L],
        phi: [f64; L],
    }
}

const STANDARD: [f64; 2] = [288., 0.665];

impl<const L: usize> View<L> {
    fn new(facts: &Facts, levels: &Levels<L>, ground: f64, air: &Air<L>) -> Self {
        let exner = (air.ps / P0).powf(facts.kappa());
        let [t, power] = STANDARD;
        let part = t * exner.powf(power - 1.);
        let theta = from_fn(|k| air.theta[k] - part * levels.standard[k]);
        let below = ground - facts.heat * (t - part * exner) / power;
        Self {
            exner,
            theta,
            phi: levels.heights(facts.heat, exner, &theta).map(|p| p + below),
        }
    }
}

type AirAt<'a, const L: usize> = (
    &'a mut f64,
    &'a mut [f64; L],
    &'a mut [[f64; L]; 3],
    &'a mut [f64; L],
);
type ViewAt<'a, const L: usize> = (&'a mut f64, &'a mut [f64; L], &'a mut [f64; L]);

/// Room for the work of one step.
pub struct Flow<const L: usize> {
    next: Airs<L>,
    view: Views<L>,
    push: Vec<[[f64; L]; 3]>,
    flux: Fluxes<L>,
}

const UPWIND: f64 = 0.25;

/// Value at the edge between `a` and `b`, with the cells `s` and `t` behind
/// them: fourth order, less a part of the upwind-biased third order, which
/// damps what the grid cannot carry (Skamarock and Gassmann 2011).
/// `against` is `UPWIND` for a flow from `a` to `b` and `-UPWIND` for one back.
fn between([s, a, b, t]: [f64; 4], against: f64) -> f64 {
    (7. * (a + b) - (s + t) + against * (t - s - 3. * (b - a))) * (1. / 12.)
}

/// The same for vapour, second order in place and time and limited (van Leer
/// 1974), so that it makes no new extremes. `share` is the part of a cell
/// that crosses in one step.
fn limited(behind: f64, from: f64, to: f64, share: f64) -> f64 {
    let (a, b) = (from - behind, to - from);
    if a * b <= 0. {
        from
    } else {
        from + (1. - share) * a * b / (a + b)
    }
}

impl<const L: usize> Flow<L> {
    pub fn new(grid: &Grid) -> Self {
        let none = Air {
            ps: 0.,
            theta: [0.; L],
            wind: [[0.; L]; 3],
            vapour: [0.; L],
        };
        let flat = View {
            exner: 0.,
            theta: [0.; L],
            phi: [0.; L],
        };
        let cells = grid.cells.len();
        Self {
            next: Airs::new(vec![none; cells]),
            view: Views::new(vec![flat; cells]),
            push: vec![[[0.; L]; 3]; cells],
            flux: Fluxes::new(vec![Flux::NONE; grid.edges.len()]),
        }
    }

    pub fn step(
        &mut self,
        facts: &Facts,
        grid: &Grid,
        levels: &Levels<L>,
        ground: &[f64],
        air: &mut Airs<L>,
        dt: f64,
    ) {
        (self.next.cells(), self.view.cells())
            .into_par_iter()
            .enumerate()
            .with_min_len(CHUNK)
            .for_each(|(c, (next, view))| {
                let start = air.at(c);
                View::new(facts, levels, ground[c], &start).write(view);
                start.write(next);
            });
        for (part, last) in [(dt / 3., false), (dt / 2., false), (dt, true)] {
            self.push(facts, grid, levels);
            self.fluxes(facts, grid, levels, last.then_some((&*air, dt)));
            self.update(facts, grid, levels, ground, air, part, last);
        }
        std::mem::swap(air, &mut self.next);
    }

    /// What the pressure does to the air, m/s2.
    fn push(&mut self, facts: &Facts, grid: &Grid, levels: &Levels<L>) {
        let view = &self.view;
        self.push
            .par_iter_mut()
            .enumerate()
            .with_min_len(CHUNK)
            .for_each(|(c, push)| {
                let cell = &grid.cells[c];
                *push = [[0.; L]; 3];
                for (slope, &n) in cell.slope.iter().zip(&cell.near) {
                    let (here, there) = (view.at(c), view.at(n));
                    let rise = facts.heat * (there.exner - here.exner) * 0.5;
                    let step: [f64; L] = from_fn(|k| {
                        there.phi[k] - here.phi[k]
                            + rise * levels.exner[k] * (here.theta[k] + there.theta[k])
                    });
                    for (axis, s) in push.iter_mut().zip(slope) {
                        for k in 0..L {
                            axis[k] -= s * step[k];
                        }
                    }
                }
            });
    }

    /// What crosses each edge. Vapour moves once per step, with the air of the
    /// last stage, so that evenly mixed vapour stays even. It then needs the
    /// air at the start of the step, and how long the step is.
    fn fluxes(
        &mut self,
        facts: &Facts,
        grid: &Grid,
        levels: &Levels<L>,
        last: Option<(&Airs<L>, f64)>,
    ) {
        let (next, view, push) = (&self.next, &self.view, &self.push);
        self.flux
            .cells()
            .enumerate()
            .with_min_len(2 * CHUNK)
            .for_each(|(e, (flow, theta, wind, vapour))| {
                let edge = &grid.edges[e];
                let [a, b] = edge.cells;
                let [p, q] = [a, b].map(|c| next.ps[c]);
                let half = edge.length / 2.;
                let along = |v: &[[f64; L]; 3], k: usize| {
                    v[0][k] * edge.normal[0] + v[1][k] * edge.normal[1] + v[2][k] * edge.normal[2]
                };
                // Wind and pressure sit in the same place, so a pressure that
                // alternates from cell to cell pushes nothing. Rhie and Chow 1983:
                // add what the step across this edge pushes beyond the mean of
                // both cells. It is of fourth order, and strongest for sound.
                let sound =
                    (facts.gas / (1. - facts.kappa()) * view.exner[a] * next.theta[a][L - 1])
                        .sqrt();
                let (delay, per_gap) = (edge.gap / (8. * sound), 1. / edge.gap);
                let rise = view.exner[b] - view.exner[a];
                for k in 0..L {
                    let lift =
                        facts.heat * levels.exner[k] * (view.theta[a][k] + view.theta[b][k]) * 0.5;
                    let here = -(view.phi[b][k] - view.phi[a][k] + lift * rise) * per_gap;
                    let around = (along(&push[a], k) + along(&push[b], k)) * 0.5;
                    let extra = (p + q) * delay * (here - around);
                    flow[k] =
                        half * (p * along(&next.wind[a], k) + q * along(&next.wind[b], k) + extra);
                }
                let [s, t] = edge.behind;
                let row = [s, a, b, t];
                let carry = |out: &mut [f64; L], [s, a, b, t]: [&[f64; L]; 4]| {
                    for k in 0..L {
                        let against = UPWIND.copysign(flow[k]);
                        out[k] = flow[k] * between([s[k], a[k], b[k], t[k]], against);
                    }
                };
                carry(theta, row.map(|c| &next.theta[c]));
                for (x, wind) in wind.iter_mut().enumerate() {
                    carry(wind, row.map(|c| &next.wind[c][x]));
                }
                let Some((air, dt)) = last else { return };
                let share = dt / (air.ps[a] * edge.length * edge.gap);
                let [s, a, b, t] = row.map(|c| &air.vapour[c]);
                for k in 0..L {
                    let f = flow[k];
                    let moved = (f * share).abs();
                    vapour[k] = f * if f > 0. {
                        limited(s[k], a[k], b[k], moved)
                    } else {
                        limited(t[k], b[k], a[k], moved)
                    };
                }
            });
    }

    /// Moves `next` to `dt` after `air` with the fluxes of `next`.
    #[expect(
        clippy::too_many_arguments,
        reason = "three states of the air and its grid"
    )]
    fn update(
        &mut self,
        facts: &Facts,
        grid: &Grid,
        levels: &Levels<L>,
        ground: &[f64],
        air: &Airs<L>,
        dt: f64,
        last: bool,
    ) {
        let (flux, push) = (&self.flux, &self.push);
        let each = |(c, (to, view)): (usize, (AirAt<L>, ViewAt<L>))| {
            let (cell, start, mut next) = (&grid.cells[c], air.at(c), Air::read(&to));
            let mut out = Flux::<L>::NONE;
            for &(e, sign) in &cell.edge {
                let s = sign / cell.area;
                let (air, theta, wind) = (&flux.air[e], &flux.theta[e], &flux.wind[e]);
                for k in 0..L {
                    out.air[k] += s * air[k];
                    out.theta[k] += s * theta[k];
                    for x in 0..3 {
                        out.wind[x][k] += s * wind[x][k];
                    }
                }
            }
            let falling = -(0..L).map(|k| out.air[k] * levels.thick[k]).sum::<f64>();
            // Air that sinks through the base of each layer, Pa/s.
            let mut sink = [0.; L];
            let mut down = 0.;
            for k in 0..L - 1 {
                down -= levels.thick[k] * (out.air[k] + falling);
                sink[k] = down;
            }
            let ps = start.ps + dt * falling;
            let per_ps = 1. / ps;
            // What crosses the levels takes the mean of the two layers.
            let through = |v: &[f64; L], k: usize| {
                let base = |k: usize| sink[k] * (v[k] + v[k + 1]) / 2.;
                (if k + 1 < L { base(k) } else { 0. } - if k > 0 { base(k - 1) } else { 0. })
                    * levels.per_thick[k]
            };
            let theta = from_fn(|k| {
                (start.ps * start.theta[k] - dt * (out.theta[k] + through(&next.theta, k))) * per_ps
            });
            // Coriolis: the part of the spin along the vertical.
            let turn = 2. * facts.spin() * cell.up[1];
            let up = cell.up;
            let mut wind = [[0.; L]; 3];
            for k in 0..L {
                let v: V3 = from_fn(|x| next.wind[x][k]);
                let side = super::grid::cross(up, v);
                let new: V3 = from_fn(|x| {
                    let force = next.ps * (push[c][x][k] - turn * side[x]);
                    (start.ps * start.wind[x][k]
                        + dt * (force - out.wind[x][k] - through(&next.wind[x], k)))
                        * per_ps
                });
                let rising = super::grid::dot(new, up);
                for x in 0..3 {
                    wind[x][k] = new[x] - rising * up[x];
                }
            }
            (next.ps, next.theta, next.wind) = (ps, theta, wind);
            if !last {
                View::new(facts, levels, ground[c], &next).write(view);
                next.write(to);
                return;
            }
            let q = &start.vapour;
            let mut mass: [f64; L] = from_fn(|k| start.ps * q[k] * levels.thick[k]);
            for &(e, sign) in &cell.edge {
                for k in 0..L {
                    mass[k] -= dt * sign / cell.area * flux.vapour[e][k] * levels.thick[k];
                }
            }
            for k in 0..L - 1 {
                let f = dt * sink[k];
                let moved = f * if f > 0. {
                    limited(
                        q[k.saturating_sub(1)],
                        q[k],
                        q[k + 1],
                        f / (start.ps * levels.thick[k]),
                    )
                } else {
                    limited(
                        q[(k + 2).min(L - 1)],
                        q[k + 1],
                        q[k],
                        -f / (start.ps * levels.thick[k + 1]),
                    )
                };
                mass[k] -= moved;
                mass[k + 1] += moved;
            }
            // A layer that gave more than it had takes it back from its neighbour.
            for k in 0..L - 1 {
                mass[k + 1] += mass[k].min(0.);
                mass[k] = mass[k].max(0.);
            }
            for k in (1..L).rev() {
                mass[k - 1] += mass[k].min(0.);
                mass[k] = mass[k].max(0.);
            }
            next.vapour = from_fn(|k| mass[k] / (ps * levels.thick[k]));
            next.write(to);
        };
        (self.next.cells(), self.view.cells())
            .into_par_iter()
            .enumerate()
            .with_min_len(CHUNK)
            .for_each(each);
    }
}

#[cfg(test)]
mod tests {
    use super::super::grid::{Cell, cross, dot, east};
    use super::*;

    const G: f64 = 9.80665;

    /// Thinner layers at the ground and at the top.
    fn even<const L: usize>() -> [f64; L] {
        from_fn(|k| {
            let x = (k + 1) as f64 / L as f64;
            x - 0.4 * (std::f64::consts::TAU * x).sin() / std::f64::consts::TAU
        })
    }

    fn still<const L: usize>(ps: f64, t: impl Fn(usize) -> f64, levels: &Levels<L>) -> Air<L> {
        let exner = (ps / P0).powf(Facts::earth().kappa());
        Air {
            ps,
            theta: from_fn(|k| t(k) / (exner * levels.exner[k])),
            wind: [[0.; L]; 3],
            vapour: [0.; L],
        }
    }

    /// Runs `days` without vapour. `force` acts on each column after each step.
    fn run<const L: usize>(
        days: usize,
        ground: impl Fn(&Cell) -> f64,
        start: impl Fn(&Cell, &Levels<L>) -> Air<L>,
        mut force: impl FnMut(usize, &Cell, &Levels<L>, &mut Air<L>, f64),
    ) -> (Grid, Airs<L>, Airs<L>) {
        let (n, facts) = (24, Facts::earth());
        let (grid, levels) = (Grid::new(n, facts.radius), Levels::new(&facts, even()));
        let ground: Vec<f64> = grid.cells.iter().map(ground).collect();
        let first = Airs::new(grid.cells.iter().map(|c| start(c, &levels)));
        let mut air = first.clone();
        let mut flow = Flow::new(&grid);
        for step in 0..days * 4 * n {
            flow.step(&facts, &grid, &levels, &ground, &mut air, 21600. / n as f64);
            for (i, cell) in grid.cells.iter().enumerate() {
                let mut one = air.at(i);
                force(step, cell, &levels, &mut one, 21600. / n as f64);
                (air.theta[i], air.wind[i]) = (one.theta, one.wind);
            }
        }
        (grid, first, air)
    }

    /// Mean change of the wind, m/s.
    fn change<const L: usize>((grid, first, last): (Grid, Airs<L>, Airs<L>)) -> f64 {
        let square = |c: usize| {
            (0..3 * L)
                .map(|i| (first.wind[c][i % 3][i / 3] - last.wind[c][i % 3][i / 3]).powi(2))
                .sum::<f64>()
        };
        (grid.mean(square) / L as f64).sqrt()
    }

    /// Air of one temperature that turns with the facts, only 30 m/s faster,
    /// is an exact solution.
    #[test]
    fn solid_rotation_stays() {
        let (facts, t, u) = (Facts::earth(), 280., 30.);
        let start = |c: &Cell, levels: &Levels<5>| {
            let swirl = u * (facts.radius * facts.spin() + u / 2.) * c.lat.sin().powi(2);
            let wind = east(c.lon).map(|e| [e * u * c.lat.cos(); 5]);
            Air {
                wind,
                ..still(P0 * (-swirl / (facts.gas * t)).exp(), |_| t, levels)
            }
        };
        let moved = change(run(5, |_| 0., start, |_, _, _, _, _| ()));
        assert!(moved < 0.8, "{moved} m/s");
    }

    /// Air at rest over a mountain of 4 km stays at rest, also when it is
    /// 28 K colder than the standard atmosphere.
    #[test]
    fn rest_over_a_mountain_stays() {
        let height =
            |c: &Cell| 4000. * (-((c.lat - 0.6).powi(2) + (c.lon - 1.).powi(2)) / 0.06).exp();
        let start = |c: &Cell, levels: &Levels<5>| {
            let power = Facts::earth().gas * 0.004 / G;
            let ps = P0 * (1. - 0.004 * height(c) / 260.).powf(1. / power);
            still(ps, |k| 260. * (ps * levels.mid[k] / P0).powf(power), levels)
        };
        let moved = change(run(5, |c| G * height(c), start, |_, _, _, _, _| ()));
        assert!(moved < 0.05, "{moved} m/s");
    }

    /// The benchmark of Held and Suarez 1994: a jet of about 30 m/s near 45
    /// degrees over west winds of about 8 m/s at the ground.
    #[test]
    #[ignore = "takes minutes"]
    fn held_suarez_climate() {
        // Mean eastward wind of layer 2, near 250 hPa, and of the lowest, in
        // bands of 5 degrees over the last 300 of 500 days.
        let mut bands = [[0.; 3]; 36];
        let force = |step: usize, c: &Cell, levels: &Levels<8>, a: &mut Air<8>, dt: f64| {
            let (up2, flat2) = (c.lat.sin().powi(2), c.lat.cos().powi(2));
            for k in 0..8 {
                let p = a.ps * levels.mid[k] / P0;
                let low = ((levels.mid[k] - 0.7) / 0.3).max(0.);
                let rate = dt / 86400. * (1. / 40. + (1. / 4. - 1. / 40.) * low * flat2 * flat2);
                let aim = ((315. - 60. * up2 - 10. * p.ln() * flat2) * p.powf(2. / 7.)).max(200.);
                let exner = (a.ps / P0).powf(Facts::earth().kappa()) * levels.exner[k];
                a.theta[k] = (a.theta[k] + rate * aim / exner) / (1. + rate);
                a.wind
                    .iter_mut()
                    .for_each(|w| w[k] /= 1. + low * dt / 86400.);
            }
            if step >= 200 * 96 {
                let band = &mut bands[((c.lat.to_degrees() + 90.) / 5.) as usize];
                let along = |k: usize| dot(a.wind.map(|w| w[k]), east(c.lon));
                band.iter_mut()
                    .zip([along(2), along(7), 1.])
                    .for_each(|(b, v)| *b += v);
            }
        };
        run(
            500,
            |_| 0.,
            |c, l| still(P0, |_| 280. + cross(c.up, [0.3, 0.5, 0.8])[0], l),
            force,
        );
        let strongest = |i: usize| {
            (18..36)
                .map(|b| (bands[b][i] / bands[b][2], b * 5 - 90))
                .fold((0., 0), |a, b| if b.0 > a.0 { b } else { a })
        };
        let [(jet, at), (ground, _)] = [0, 1].map(strongest);
        println!("jet of {jet:.1} m/s from {at} degrees, {ground:.1} m/s at the ground");
        assert!(
            (25. ..36.).contains(&jet) && (35..50).contains(&at) && (5. ..13.).contains(&ground)
        );
    }
}
