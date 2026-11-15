//! Independent offline trajectory QP; never compiled into simulation.
const DOF: usize = 8;
struct Inequality {
    tick: usize,
    previous: bool,
    gradient: [f64; 16],
    residual: f64,
}
fn row_dot(row: &Inequality, values: &[[f64; DOF]]) -> f64 {
    (0..if row.previous { 16 } else { 8 })
        .map(|a| row.gradient[a] * values[row.tick - usize::from(a >= DOF)][a % DOF])
        .sum()
}
pub(super) fn project(rows: &[(usize, bool, [f64; 16], f64)], n: usize) -> (Vec<[f64; 8]>, f64) {
    let rows: Vec<_> = rows
        .iter()
        .map(|&(tick, previous, gradient, residual)| Inequality {
            tick,
            previous,
            gradient,
            residual,
        })
        .collect();
    reference_qp(&rows, n)
}
fn reference_qp(rows: &[Inequality], n: usize) -> (Vec<[f64; DOF]>, f64) {
    let mut delta = vec![[0.0; DOF]; n];
    let mut slack: Vec<_> = rows.iter().map(|r| (-r.residual).max(0.001)).collect();
    let mut dual = vec![1.0; rows.len()];
    for _ in 0..45 {
        let mu = slack.iter().zip(&dual).map(|(s, l)| s * l).sum::<f64>()
            / f64::from(u32::try_from(rows.len()).expect("constraint count fits u32"));
        let primal: Vec<_> = rows
            .iter()
            .zip(&slack)
            .map(|(r, s)| row_dot(r, &delta) + r.residual + s)
            .collect();
        let cent: Vec<_> = slack
            .iter()
            .zip(&dual)
            .map(|(s, l)| s * l - 0.1 * mu)
            .collect();
        let mut diagonal = vec![[[0.0; DOF]; DOF]; n];
        let mut lower = vec![[[0.0; DOF]; DOF]; n];
        let mut rhs: Vec<_> = delta.iter().map(|p| p.map(|v| -v)).collect();
        for d in &mut diagonal {
            for (i, row) in d.iter_mut().enumerate() {
                row[i] = 1.0;
            }
        }
        for (j, row) in rows.iter().enumerate() {
            let len = if row.previous { 2 * DOF } else { DOF };
            let ratio = (dual[j] / slack[j]).min(1e10);
            let factor = -dual[j] + cent[j] / slack[j] - ratio * primal[j];
            for a in 0..len {
                if row.gradient[a] == 0.0 {
                    continue;
                }
                let at = row.tick - usize::from(a >= DOF);
                rhs[at][a % DOF] += row.gradient[a] * factor;
                for b in 0..len {
                    if row.gradient[b] == 0.0 {
                        continue;
                    }
                    let value = ratio * row.gradient[a] * row.gradient[b];
                    let bt = row.tick - usize::from(b >= DOF);
                    if at == bt {
                        diagonal[at][a % DOF][b % DOF] += value;
                    } else if at > bt {
                        lower[at][a % DOF][b % DOF] += value;
                    }
                }
            }
        }
        let direction = block_solve(diagonal, &lower, rhs);
        if direction.iter().flatten().any(|d| !d.is_finite()) {
            break;
        }
        let ds: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(j, row)| -primal[j] - row_dot(row, &direction))
            .collect();
        let dl: Vec<_> = ds
            .iter()
            .enumerate()
            .map(|(j, ds)| (-cent[j] - dual[j] * ds) / slack[j])
            .collect();
        let mut rate = 1.0_f64;
        for j in 0..rows.len() {
            if ds[j] < 0.0 {
                rate = rate.min(-0.99 * slack[j] / ds[j]);
            }
            if dl[j] < 0.0 {
                rate = rate.min(-0.99 * dual[j] / dl[j]);
            }
        }
        for (p, d) in delta.iter_mut().zip(direction) {
            for a in 0..DOF {
                p[a] += rate * d[a];
            }
        }
        for j in 0..rows.len() {
            slack[j] += rate * ds[j];
            dual[j] += rate * dl[j];
        }
        let residual = rows
            .iter()
            .map(|r| row_dot(r, &delta) + r.residual)
            .fold(0.0_f64, f64::max);
        if residual < 1e-8 && mu < 1e-9 {
            break;
        }
        if slack.iter().any(|s| *s < 1e-18) || dual.iter().any(|l| *l > 1e16) {
            break;
        }
    }
    let residual = rows
        .iter()
        .map(|r| row_dot(r, &delta) + r.residual)
        .fold(0.0_f64, f64::max);
    (delta, residual)
}

type Matrix = [[f64; DOF]; DOF];

#[cfg(test)]
fn inverse(matrix: Matrix) -> Matrix {
    let mut rows = [[0.0; 2 * DOF]; DOF];
    for i in 0..DOF {
        for j in 0..DOF {
            rows[i][j] = matrix[i][j];
        }
        rows[i][DOF + i] = 1.0;
    }
    for col in 0..DOF {
        let pivot = (col..DOF)
            .max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))
            .expect("the pivot range contains its diagonal");
        rows.swap(col, pivot);
        let divisor = rows[col][col];
        assert!(divisor.abs() > 1e-14, "singular damped trajectory solve");
        for value in &mut rows[col] {
            *value /= divisor;
        }
        let pivot_row = rows[col];
        for (i, row) in rows.iter_mut().enumerate() {
            if i != col {
                let factor = row[col];
                for (value, pivot) in row.iter_mut().zip(pivot_row) {
                    *value -= factor * pivot;
                }
            }
        }
    }
    std::array::from_fn(|i| std::array::from_fn(|j| rows[i][DOF + j]))
}

// The identity regularizer in hard_qp makes the diagonal blocks invertible.
#[cfg(test)]
fn block_solve(
    mut diagonal: Vec<Matrix>,
    lower: &[Matrix],
    mut rhs: Vec<[f64; DOF]>,
) -> Vec<[f64; DOF]> {
    let n = diagonal.len();
    let mut inverses = vec![[[0.0; DOF]; DOF]; n];
    for t in 0..n {
        if t > 0 {
            let e: Matrix = std::array::from_fn(|a| {
                std::array::from_fn(|b| {
                    (0..DOF)
                        .map(|k| lower[t][a][k] * inverses[t - 1][k][b])
                        .sum()
                })
            });
            for a in 0..DOF {
                for b in 0..DOF {
                    diagonal[t][a][b] -= (0..DOF).map(|k| e[a][k] * lower[t][b][k]).sum::<f64>();
                }
                rhs[t][a] -= (0..DOF).map(|k| e[a][k] * rhs[t - 1][k]).sum::<f64>();
            }
        }
        inverses[t] = inverse(diagonal[t]);
    }
    let mut out = vec![[0.0; DOF]; n];
    for t in (0..n).rev() {
        let mut b = rhs[t];
        if t + 1 < n {
            for a in 0..DOF {
                b[a] -= (0..DOF)
                    .map(|k| lower[t + 1][k][a] * out[t + 1][k])
                    .sum::<f64>();
            }
        }
        out[t] = std::array::from_fn(|a| (0..DOF).map(|k| inverses[t][a][k] * b[k]).sum());
    }
    out
}
