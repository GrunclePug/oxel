//! The pressure that keeps air from piling up. Air that is heavier below than
//! above keeps `density * wind` free of sources (Ogura and Phillips 1962), so
//! sound does not count and a step may be long. It is found exactly in one go:
//! waves across, one column of cells for each of them (Schumann and Sweet 1988).
use super::{Cell, EAST, NORTH, UP, carry::Flows, shape::Shape};
use rayon::prelude::*;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{f64::consts::TAU, sync::Arc};

pub(super) struct Press {
    side: usize,
    cell: f32,
    ways: [Arc<dyn Fft<f32>>; 2],
    /// Air in the middle of each level and at the faces from the ground up, kg/m3.
    density: Vec<f32>,
    faces: Vec<f32>,
    /// Height of each level, and from its middle to that below, m.
    thick: Vec<f32>,
    gaps: Vec<f32>,
    /// Of the solved columns, for each wave and level: what is left of the level
    /// above, and one over the pivot.
    above: Vec<f32>,
    pivots: Vec<f32>,
    waves: Vec<Complex32>,
    /// Pressure over density times the step, m2/s.
    field: Vec<f32>,
}

impl Press {
    /// `density` in the middle of each level.
    pub fn new(shape: &Shape, density: &[f64]) -> Self {
        let (n, levels) = (shape.side, shape.levels);
        assert!(n.is_power_of_two() && density.len() == levels);
        let middles = shape.middles();
        let edges: Vec<f64> = (0..=levels).map(|k| shape.height(k as f64)).collect();
        let thick: Vec<f64> = edges.windows(2).map(|e| e[1] - e[0]).collect();
        let gap = |k: usize| middles[k] - middles[k - 1];
        let face = |k: usize| 0.5 * (density[k - 1] + density[k]);
        // How much a level takes from the one below it.
        let pull = |k: usize| {
            if k == 0 || k == levels {
                0.
            } else {
                face(k) / gap(k)
            }
        };
        let bend =
            |m: usize| (2. - 2. * (TAU * m as f64 / n as f64).cos()) / (shape.cell * shape.cell);
        let area = n * n;
        let (mut above, mut pivots) = (vec![0f32; area * levels], vec![0f32; area * levels]);
        for wave in 0..area {
            let across = bend(wave % n) + bend(wave / n);
            let mut before = 0.;
            for k in 0..levels {
                let (down, up) = (pull(k) / thick[k], pull(k + 1) / thick[k]);
                let mut middle = -density[k] * across - down - up;
                // The mean pressure is free. Any will do.
                if wave == 0 && k == 0 {
                    middle -= 1.;
                }
                let pivot = 1. / (middle - down * before);
                before = up * pivot;
                (above[k * area + wave], pivots[k * area + wave]) = (before as f32, pivot as f32);
            }
        }
        let mut planner = FftPlanner::new();
        let narrow = |v: Vec<f64>| v.into_iter().map(|x| x as f32).collect::<Vec<_>>();
        Self {
            side: n,
            cell: shape.cell as f32,
            ways: [planner.plan_fft_forward(n), planner.plan_fft_inverse(n)],
            faces: narrow(
                (0..=levels)
                    .map(|k| if k == 0 || k == levels { 0. } else { face(k) })
                    .collect(),
            ),
            gaps: narrow(
                (0..=levels)
                    .map(|k| if k == 0 || k == levels { 1. } else { gap(k) })
                    .collect(),
            ),
            density: narrow(density.to_vec()),
            thick: narrow(thick),
            above,
            pivots,
            waves: vec![Complex32::ZERO; area * levels],
            field: vec![0.; area * levels],
        }
    }

    /// Waves across a level, there or back.
    fn transform(way: &dyn Fft<f32>, n: usize, level: &mut [Complex32], room: &mut Room) {
        for _ in 0..2 {
            way.process_with_scratch(level, &mut room.scratch);
            for j in 0..n {
                for i in 0..n {
                    room.turned[i * n + j] = level[j * n + i];
                }
            }
            level.copy_from_slice(&room.turned);
        }
    }

    /// Takes out of the wind what would pile up or thin out the air, and tells what goes
    /// through the faces between the cells then.
    pub fn level_out(&mut self, air: &mut [Cell], flows: &mut Flows) {
        let Self {
            side,
            cell,
            ways,
            density,
            faces,
            thick,
            gaps,
            above,
            pivots,
            waves,
            field,
        } = self;
        let (n, cell, ways) = (*side, *cell, &*ways);
        let (area, wrap, levels) = (n * n, n - 1, density.len());
        let room = || Room {
            turned: vec![Complex32::ZERO; area],
            scratch: vec![Complex32::ZERO; ways[0].get_inplace_scratch_len().max(1)],
        };
        let still = &*air;
        waves
            .par_chunks_mut(area)
            .enumerate()
            .for_each_init(room, |room, (k, level)| {
                let here = &still[k * area..][..area];
                let below = &still[k.saturating_sub(1) * area..][..area];
                let over = &still[(k + 1).min(levels - 1) * area..][..area];
                let across = density[k] / (2. * cell);
                let [low, high] = [faces[k], faces[k + 1]].map(|f| 0.5 * f / thick[k]);
                for j in 0..n {
                    let [south, north] = [(j + wrap) & wrap, (j + 1) & wrap].map(|j| j * n);
                    for i in 0..n {
                        let at = j * n + i;
                        let [west, east] = [(i + wrap) & wrap, (i + 1) & wrap].map(|i| j * n + i);
                        let flat = here[east][EAST] - here[west][EAST] + here[north + i][NORTH]
                            - here[south + i][NORTH];
                        let up = high * (here[at][UP] + over[at][UP])
                            - low * (here[at][UP] + below[at][UP]);
                        level[at] = Complex32::new(across * flat + up, 0.);
                    }
                }
                Self::transform(&*ways[0], n, level, room);
            });
        // Up through all columns at once, and down again.
        for k in 0..levels {
            let (done, rest) = waves.split_at_mut(k * area);
            let down = if k == 0 {
                0.
            } else {
                faces[k] / gaps[k] / thick[k]
            };
            let pivots = &pivots[k * area..][..area];
            if k == 0 {
                for (x, p) in rest[..area].iter_mut().zip(pivots) {
                    *x *= *p;
                }
            } else {
                let below = &done[(k - 1) * area..];
                for ((x, below), p) in rest[..area].iter_mut().zip(below).zip(pivots) {
                    *x = (*x - *below * down) * *p;
                }
            }
        }
        for k in (0..levels - 1).rev() {
            let (here, over) = waves.split_at_mut((k + 1) * area);
            let above = &above[k * area..][..area];
            for ((x, over), a) in here[k * area..].iter_mut().zip(&over[..area]).zip(above) {
                *x -= *over * *a;
            }
        }
        let even = 1. / area as f32;
        waves
            .par_chunks_mut(area)
            .zip(field.par_chunks_mut(area))
            .for_each_init(room, |room, (level, field)| {
                Self::transform(&*ways[1], n, level, room);
                for (to, from) in field.iter_mut().zip(level) {
                    *to = from.re * even;
                }
            });
        let field = &*field;
        // Exactly even at the faces. The cells get the mean of what their faces get.
        let still = &*air;
        let Flows {
            east,
            north: to_north,
            up,
        } = flows;
        east.par_chunks_mut(area)
            .zip(to_north.par_chunks_mut(area))
            .zip(up.par_chunks_mut(area))
            .enumerate()
            .for_each(|(k, ((to_east, to_north), up))| {
                let (here, push) = (&still[k * area..][..area], &field[k * area..][..area]);
                let below = &still[k.saturating_sub(1) * area..][..area];
                let push_below = &field[k.saturating_sub(1) * area..][..area];
                for j in 0..n {
                    let north = ((j + 1) & wrap) * n;
                    for i in 0..n {
                        let (at, east) = (j * n + i, j * n + ((i + 1) & wrap));
                        let mean = |to: usize, way: usize| 0.5 * (here[at][way] + here[to][way]);
                        to_east[at] =
                            density[k] * (mean(east, EAST) - (push[east] - push[at]) / cell);
                        to_north[at] = density[k]
                            * (mean(north + i, NORTH) - (push[north + i] - push[at]) / cell);
                        up[at] = faces[k]
                            * (0.5 * (below[at][UP] + here[at][UP])
                                - (push[at] - push_below[at]) / gaps[k]);
                    }
                }
            });
        air.par_chunks_mut(area).enumerate().for_each(|(k, level)| {
            let here = &field[k * area..][..area];
            let below = &field[k.saturating_sub(1) * area..][..area];
            let over = &field[(k + 1).min(levels - 1) * area..][..area];
            let across = 0.5 / cell;
            // Half of the push at each face. The ground and the top give none.
            let [low, high] = [k, k + 1].map(|f| if faces[f] > 0. { 0.5 / gaps[f] } else { 0. });
            for j in 0..n {
                let [south, north] = [(j + wrap) & wrap, (j + 1) & wrap].map(|j| j * n);
                for i in 0..n {
                    let at = j * n + i;
                    let [west, east] = [(i + wrap) & wrap, (i + 1) & wrap].map(|i| j * n + i);
                    let wind = &mut level[at];
                    wind[EAST] -= across * (here[east] - here[west]);
                    wind[NORTH] -= across * (here[north + i] - here[south + i]);
                    wind[UP] -= high * (over[at] - here[at]) + low * (here[at] - below[at]);
                }
            }
        });
    }
}

struct Room {
    turned: Vec<Complex32>,
    scratch: Vec<Complex32>,
}
