//! Offline hard-inequality trajectory solve with discrete stance support.
use super::*;

// These are search margins, never the acceptance bounds in Sequence::check.
const CONTACT: f64 = 0.0295;
const MOTION: f64 = 0.0295;
const JACOBIAN_STEP: f64 = 1e-7;

#[derive(Clone)]
struct Stance {
    foot: usize,
    start: usize,
    end: usize,
    choices: Vec<SupportCell>,
}

pub(super) struct Inequality {
    pub(super) tick: usize,
    pub(super) previous: bool,
    pub(super) gradient: [f64; 2 * DOF],
    pub(super) residual: f64,
}

fn row_dot(row: &Inequality, values: &[[f64; DOF]]) -> f64 {
    let n = if row.previous { 2 * DOF } else { DOF };
    (0..n)
        .map(|a| row.gradient[a] * values[row.tick - usize::from(a >= DOF)][a % DOF])
        .sum()
}

// Infeasible-start primal-dual QP: minimize squared target displacement
// subject to every linearized inequality. No constraint is a pose cost.
pub(super) fn hard_qp(rows: &[Inequality], n: usize) -> (Vec<[f64; DOF]>, f64) {
    let mut delta = vec![[0.0; DOF]; n];
    let mut slack: Vec<_> = rows.iter().map(|r| (-r.residual).max(0.001)).collect();
    let mut dual = vec![1.0; rows.len()];
    for _ in 0..45 {
        let mu = slack.iter().zip(&dual).map(|(s, l)| s * l).sum::<f64>()
            / f64::from(u32::try_from(rows.len()).unwrap());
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
                let at = row.tick - usize::from(a >= DOF);
                rhs[at][a % DOF] += row.gradient[a] * factor;
                for b in 0..len {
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

#[test]
fn hard_qp_keeps_local_and_coupled_limits() {
    let local = Inequality {
        tick: 1,
        previous: false,
        gradient: std::array::from_fn(|a| if a == 0 { -1.0 } else { 0.0 }),
        residual: 0.25,
    };
    let edge = Inequality {
        tick: 1,
        previous: true,
        gradient: std::array::from_fn(|a| match a {
            0 => -1.0,
            DOF => 1.0,
            _ => 0.0,
        }),
        residual: 0.4,
    };
    let (solution, residual) = hard_qp(&[local, edge], 2);
    assert!(residual < 1e-7, "QP residual {residual}");
    assert!((solution[1][0] - 0.25).abs() < 1e-5);
    assert!((solution[0][0] + 0.15).abs() < 1e-5);
}

#[test]
fn inconsistent_hard_constraints_are_not_reported_feasible() {
    let rows = [-1.0, 1.0].map(|sign| Inequality {
        tick: 0,
        previous: false,
        gradient: std::array::from_fn(|a| if a == 0 { sign } else { 0.0 }),
        residual: if sign < 0.0 { 0.2 } else { -0.1 },
    });
    let (solution, residual) = hard_qp(&rows, 1);
    assert!(solution.iter().flatten().all(|v| v.is_finite()));
    assert!(
        residual >= 0.049999,
        "inconsistent QP was accepted: {residual}"
    );
}

impl Sequence {
    fn load_seed(&mut self, stairs: bool) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.orchestration/tasks/trajectory-r4-{stairs}-{:.0}.csv",
            self.scale * 180.0
        ));
        if !path.exists() {
            println!("reproducing the documented round-4 warm start");
            for refinement in 0..3 {
                self.optimize(refinement > 0);
                self.polish_cells();
                if self.check("warm start only") {
                    break;
                }
            }
            self.trace_named(stairs, "r4");
        }
        let text = std::fs::read_to_string(path).unwrap();
        for (f, line) in self.frames.iter_mut().zip(text.lines().skip(1)) {
            let values: Vec<f64> = line.split(',').map(|v| v.parse().unwrap()).collect();
            f.target = [
                values[7], values[8], values[9], values[10], values[11], values[12], values[13],
                values[14], values[15], values[26],
            ];
        }
    }

    pub(super) fn use_spherical_targets(&mut self) {
        assert!(!self.spherical);
        let before: Vec<_> = self
            .frames
            .iter()
            .enumerate()
            .map(|(t, f)| self.points(t, f.target))
            .collect();
        for t in 0..self.frames.len() {
            let mut target = self.frames[t].target;
            for i in 0..2 {
                let [hip, knee, ankle, ball] = self.legs[i].map(|j| self.frames[t].bones[j]);
                let a = hip.distance(knee);
                let b = knee.distance(ankle);
                let aim = self.sole(t, target, i) - self.frames[t].tilt[i] * (ball - ankle);
                let delta = aim - (hip - DVec3::Y * target[0] + DVec3::Z * target[9]);
                let distance = delta.length();
                target[1 + 2 * i] = libm::atan2(delta.z, -delta.y);
                target[7 + i] = libm::asin((delta.x / distance).clamp(-1.0, 1.0));
                target[2 + 2 * i] = libm::acos(
                    ((distance * distance - a * a - b * b) / (2.0 * a * b)).clamp(-1.0, 1.0),
                );
                self.frames[t].bounds[1 + 2 * i] =
                    [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2];
                self.frames[t].bounds[7 + i] =
                    [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2];
            }
            self.frames[t].target = target;
        }
        self.spherical = true;
        for (t, (f, old)) in self.frames.iter().zip(before).enumerate() {
            let now = self.points(t, f.target);
            for (a, b) in now.0.into_iter().zip(old.0) {
                assert!(
                    a.distance(b) < 1e-6,
                    "spherical conversion changed tick {t} by {}",
                    a.distance(b)
                );
            }
        }
    }

    fn cell_at(&mut self, at: DVec3) -> Option<SupportCell> {
        let hit = self
            .physics
            .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)?;
        if hit.normal.y < 0.99999 {
            return None;
        }
        let mut axes = [[0.0; 2]; 2];
        for (axis, component) in [0, 2].into_iter().enumerate() {
            for (end, sign) in [(0, -1.0), (1, 1.0)] {
                let mut inside = at[component];
                let mut boundary = inside + sign * 2.0;
                for step in 1..=100 {
                    let mut probe = at;
                    probe[component] += sign * f64::from(step) * 0.02;
                    if self
                        .physics
                        .ray_cast(probe + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                        .is_none_or(|h| (h.point.y - hit.point.y).abs() > 0.001)
                    {
                        let mut outside = probe[component];
                        for _ in 0..24 {
                            probe[component] = (inside + outside) * 0.5;
                            if self
                                .physics
                                .ray_cast(probe + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                                .is_some_and(|h| (h.point.y - hit.point.y).abs() < 0.001)
                            {
                                inside = probe[component];
                            } else {
                                outside = probe[component];
                            }
                        }
                        boundary = inside - sign * 1e-6;
                        break;
                    }
                    inside = probe[component];
                }
                axes[axis][end] = boundary;
            }
        }
        Some(SupportCell {
            height: hit.point.y,
            axes,
            gradient: [0.0; 2],
        })
    }

    fn stances(&mut self) -> Vec<Stance> {
        let mut out = Vec::new();
        for foot in 0..2 {
            let mut t = 0;
            while t < self.frames.len() {
                if !self.frames[t].planted[foot] {
                    t += 1;
                    continue;
                }
                let start = t;
                while t < self.frames.len() && self.frames[t].planted[foot] {
                    t += 1;
                }
                let end = t;
                let centre = (start..end)
                    .map(|j| self.world_sole(j, self.frames[j].target, foot))
                    .sum::<DVec3>()
                    / f64::from(u32::try_from(end - start).unwrap());
                let mut choices: Vec<SupportCell> = Vec::new();
                for offset in [0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75] {
                    if let Some(cell) = self.cell_at(centre + DVec3::Z * offset)
                        && !choices
                            .iter()
                            .any(|c| (c.height - cell.height).abs() < 0.001)
                    {
                        choices.push(cell);
                    }
                }
                assert!(!choices.is_empty());
                out.push(Stance {
                    foot,
                    start,
                    end,
                    choices,
                });
            }
        }
        out.sort_by_key(|s| s.start);
        out
    }

    fn assign(&mut self, stances: &[Stance], choices: &[usize]) {
        for (s, &choice) in stances.iter().zip(choices) {
            for f in &mut self.frames[s.start..s.end] {
                f.cells[s.foot] = Some(s.choices[choice]);
            }
        }
    }

    fn hard_local(&self, t: usize, target: [f64; DOF], p: ([DVec3; 9], f64)) -> Vec<f64> {
        let f = &self.frames[t];
        let mut out = vec![p.1 * self.scale - 0.0005];
        for i in 0..2 {
            if !f.planted[i] {
                continue;
            }
            let at = f.walker.body.feet
                + DQuat::from_rotation_y(f.walker.facing)
                    * (f.bones[self.legs[i][3]] + p.0[4 + i * 4])
                    * self.scale;
            let cell = f.cells[i].unwrap();
            let support = cell.height + cell.gradient[0] * at.x + cell.gradient[1] * at.z;
            let error = p.0[4 + i * 4].y * self.scale + f.walker.body.feet.y - support;
            out.extend([error - CONTACT, -error - CONTACT]);
            for (axis, component) in [0, 2].into_iter().enumerate() {
                out.extend([
                    cell.axes[axis][0] + 0.0001 - at[component],
                    at[component] - cell.axes[axis][1] + 0.0001,
                ]);
            }
        }
        for (value, [lo, hi]) in target.into_iter().zip(f.bounds) {
            out.extend([lo - value, value - hi]);
        }
        out
    }

    fn hard_edge(&self, t: usize, a: [DVec3; 9], b: [DVec3; 9]) -> Vec<f64> {
        let mut out = Vec::new();
        let f = &self.frames[t];
        let prev = &self.frames[t - 1];
        for j in 0..9 {
            out.push((a[j] - b[j]).length() * self.scale - MOTION);
            let bone = if j == 0 {
                self.pelvis
            } else {
                self.legs[(j - 1) / 4][(j - 1) % 4]
            };
            let at = f.walker.body.feet
                + DQuat::from_rotation_y(f.walker.facing) * (f.bones[bone] + a[j]) * self.scale;
            let old = prev.walker.body.feet
                + DQuat::from_rotation_y(prev.walker.facing)
                    * (prev.bones[bone] + b[j])
                    * self.scale;
            out.push(at.distance(old) - 0.1495);
        }
        out
    }

    fn hard_score(&self, targets: &[[f64; DOF]]) -> (f64, usize) {
        let points: Vec<_> = targets
            .iter()
            .enumerate()
            .map(|(t, &p)| self.points(t, p))
            .collect();
        let mut worst = (0.0_f64, 0);
        for t in 31..targets.len() {
            let residual = self
                .hard_local(t, targets[t], points[t])
                .into_iter()
                .chain(self.hard_edge(t, points[t].0, points[t - 1].0));
            for r in residual {
                if r > worst.0 {
                    worst = (r, t);
                }
            }
        }
        worst
    }

    fn project_hard(&mut self) -> (f64, usize) {
        let mut targets: Vec<_> = self.frames.iter().map(|f| f.target).collect();
        for iteration in 0..50 {
            let points: Vec<_> = targets
                .iter()
                .enumerate()
                .map(|(t, &p)| self.points(t, p))
                .collect();
            let increments: Vec<[f64; DOF]> = targets
                .iter()
                .enumerate()
                .map(|(t, p)| {
                    std::array::from_fn(|a| {
                        if p[a] + JACOBIAN_STEP > self.frames[t].bounds[a][1] {
                            -JACOBIAN_STEP
                        } else {
                            JACOBIAN_STEP
                        }
                    })
                })
                .collect();
            let shifted: Vec<[_; DOF]> = targets
                .iter()
                .enumerate()
                .map(|(t, &p)| {
                    std::array::from_fn(|axis| {
                        let mut q = p;
                        q[axis] += increments[t][axis];
                        self.points(t, q)
                    })
                })
                .collect();
            let reverse: Vec<[_; DOF]> = targets
                .iter()
                .enumerate()
                .map(|(t, &p)| {
                    std::array::from_fn(|axis| {
                        let mut q = p;
                        q[axis] -= increments[t][axis];
                        let [lo, hi] = self.frames[t].bounds[axis];
                        (q, (lo..=hi).contains(&q[axis]), self.points(t, q))
                    })
                })
                .collect();
            let mut rows = Vec::new();
            for t in 31..targets.len() {
                let local = self.hard_local(t, targets[t], points[t]);
                let derivatives: [_; DOF] = std::array::from_fn(|axis| {
                    let mut q = targets[t];
                    q[axis] += increments[t][axis];
                    let other = if reverse[t][axis].1 {
                        self.hard_local(t, reverse[t][axis].0, reverse[t][axis].2)
                    } else {
                        local.clone()
                    };
                    let divisor = increments[t][axis] * if reverse[t][axis].1 { 2.0 } else { 1.0 };
                    self.hard_local(t, q, shifted[t][axis])
                        .into_iter()
                        .zip(&other)
                        .map(|(a, b)| (a - b) / divisor)
                        .collect::<Vec<_>>()
                });
                for (j, &residual) in local.iter().enumerate() {
                    if residual < -0.05 {
                        continue;
                    }
                    rows.push(Inequality {
                        tick: t,
                        previous: false,
                        gradient: std::array::from_fn(|a| {
                            if a < DOF { derivatives[a][j] } else { 0.0 }
                        }),
                        residual,
                    });
                }
                let edge = self.hard_edge(t, points[t].0, points[t - 1].0);
                let derivatives: [_; 2 * DOF] = std::array::from_fn(|axis| {
                    let moved = if axis < DOF {
                        self.hard_edge(t, shifted[t][axis].0, points[t - 1].0)
                    } else {
                        self.hard_edge(t, points[t].0, shifted[t - 1][axis - DOF].0)
                    };
                    let at = t - usize::from(axis >= DOF);
                    let rev = reverse[at][axis % DOF];
                    let other = if rev.1 {
                        if axis < DOF {
                            self.hard_edge(t, rev.2.0, points[t - 1].0)
                        } else {
                            self.hard_edge(t, points[t].0, rev.2.0)
                        }
                    } else {
                        edge.clone()
                    };
                    let eps = increments[at][axis % DOF] * if rev.1 { 2.0 } else { 1.0 };
                    moved
                        .into_iter()
                        .zip(&other)
                        .map(|(a, b)| (a - b) / eps)
                        .collect::<Vec<_>>()
                });
                for (j, &residual) in edge.iter().enumerate() {
                    if residual < -0.05 {
                        continue;
                    }
                    rows.push(Inequality {
                        tick: t,
                        previous: true,
                        gradient: std::array::from_fn(|a| derivatives[a][j]),
                        residual,
                    });
                }
            }
            let (delta, linear_residual) = hard_qp(&rows, targets.len());
            if iteration % 10 == 0 {
                println!("linear hard residual {linear_residual}");
            }
            let before = self.hard_score(&targets);
            if before.0 < 1e-7 {
                break;
            }
            let largest = delta.iter().flatten().fold(0.0_f64, |m, d| m.max(d.abs()));
            let mut rate = (0.15 / largest.max(0.15)).min(1.0);
            let mut accepted = false;
            for _ in 0..18 {
                let trial: Vec<_> = targets
                    .iter()
                    .zip(&delta)
                    .enumerate()
                    .map(|(t, (p, d))| {
                        std::array::from_fn(|a| {
                            (p[a] + rate * d[a])
                                .clamp(self.frames[t].bounds[a][0], self.frames[t].bounds[a][1])
                        })
                    })
                    .collect();
                if self.hard_score(&trial).0 < before.0 {
                    targets = trial;
                    accepted = true;
                    break;
                }
                rate *= 0.5;
            }
            if iteration % 10 == 0 {
                println!("hard iteration {iteration}: {before:?}, accepted {accepted}");
            }
            if !accepted {
                println!(
                    "hard nonlinear step rejected: maximum residual {before:?}, linear residual {linear_residual}"
                );
                break;
            }
        }
        let score = self.hard_score(&targets);
        for (f, p) in self.frames.iter_mut().zip(targets) {
            f.target = p;
        }
        score
    }
}

#[test]
#[ignore = "CPU-only discrete support and hard inequality development spike"]
fn hard_stance_feasibility() {
    let mut passed = true;
    for (stairs, height) in [
        (false, 1.4),
        (false, 1.8),
        (false, 2.1),
        (true, 1.8),
        (true, 2.1),
        (true, 1.4),
    ] {
        let mut sequence = Sequence::record(stairs, height / 1.8);
        sequence.assert_runtime_baseline();
        sequence.load_seed(stairs);
        sequence.use_spherical_targets();
        if !stairs {
            sequence.trace_named(stairs, "r5-hard");
            passed &= sequence.check("recorded admissible slope");
            continue;
        }
        let stances = sequence.stances();
        let mut choices = vec![0; stances.len()];
        sequence.assign(&stances, &choices);
        let mut best = sequence.project_hard();
        println!("height {height} initial hard result {best:?}");
        let mut feasible = sequence.check("initial hard stance solve");
        for branch in 0..8 {
            if feasible {
                break;
            }
            let seed: Vec<_> = sequence.frames.iter().map(|f| f.target).collect();
            let mut winner = None;
            'alternatives: for (index, s) in stances.iter().enumerate() {
                if s.start > best.1 + 24 || s.end + 24 < best.1 {
                    continue;
                }
                for choice in 0..s.choices.len() {
                    if choice == choices[index] {
                        continue;
                    }
                    for (f, &p) in sequence.frames.iter_mut().zip(&seed) {
                        f.target = p;
                    }
                    let mut trial = choices.clone();
                    trial[index] = choice;
                    sequence.assign(&stances, &trial);
                    let score = sequence.project_hard();
                    println!(
                        "height {height} branch {branch} foot {} stance {}..{} height {}: {score:?}",
                        s.foot, s.start, s.end, s.choices[choice].height
                    );
                    let candidate_ok = sequence.check("rejected or candidate stance assignment");
                    if score.0 < best.0 || candidate_ok {
                        best = score;
                        winner = Some((
                            trial,
                            sequence.frames.iter().map(|f| f.target).collect::<Vec<_>>(),
                        ));
                    }
                    if candidate_ok {
                        feasible = true;
                        break 'alternatives;
                    }
                }
            }
            if let Some((trial, targets)) = winner {
                choices = trial;
                for (f, p) in sequence.frames.iter_mut().zip(targets) {
                    f.target = p;
                }
                sequence.assign(&stances, &choices);
            } else {
                for (f, p) in sequence.frames.iter_mut().zip(seed) {
                    f.target = p;
                }
                sequence.assign(&stances, &choices);
                break;
            }
        }
        println!("height {height} choices {choices:?} hard result {best:?}");
        sequence.trace_named(true, "r5-hard");
        passed &= sequence.check("hard discrete stance solve");
    }
    assert!(passed, "no complete hard-constrained stance trajectory");
}

#[test]
#[ignore = "diagnoses the normal-body boundary before discrete search"]
fn hard_fixed_boundary() {
    let mut sequence = Sequence::record(true, 1.0);
    sequence.load_seed(true);
    sequence.use_spherical_targets();
    let stances = sequence.stances();
    sequence.assign(&stances, &vec![0; stances.len()]);
    let score = sequence.project_hard();
    println!("fixed boundary score {score:?}");
    assert!(sequence.check("fixed boundary"));
}

#[test]
#[ignore = "tests a target-blending renderer before causal runtime integration"]
fn target_blend_feasibility() {
    let mut passed = true;
    for stairs in [false, true] {
        for height in [1.4, 1.8, 2.1] {
            let mut sequence = Sequence::record(stairs, height / 1.8);
            sequence.assert_runtime_baseline();
            sequence.use_spherical_targets();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.orchestration/tasks/trajectory-r5-hard-{stairs}-{:.0}.csv",
                height * 100.0
            ));
            let csv = std::fs::read_to_string(path)
                .expect("run hard_stance_feasibility first to record its admissible warm starts");
            for (f, line) in sequence.frames.iter_mut().zip(csv.lines().skip(1)) {
                let v: Vec<f64> = line.split(',').map(|s| s.parse().unwrap()).collect();
                f.target = [
                    v[7], v[8], v[9], v[10], v[11], v[12], v[13], v[14], v[15], v[26],
                ];
            }
            if stairs {
                let stances = sequence.stances();
                sequence.assign(&stances, &vec![0; stances.len()]);
            } else {
                for t in 0..sequence.frames.len() {
                    for i in 0..2 {
                        let at = sequence.world_sole(t, sequence.frames[t].target, i);
                        let h = sequence
                            .physics
                            .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                            .unwrap();
                        let gradient = [-h.normal.x / h.normal.y, -h.normal.z / h.normal.y];
                        sequence.frames[t].cells[i] = Some(SupportCell {
                            height: h.point.y - gradient[0] * h.point.x - gradient[1] * h.point.z,
                            gradient,
                            axes: [[-20.0, 20.0]; 2],
                        });
                    }
                }
            }
            sequence.target_blend = true;
            sequence.check("initial target blend");
            let mut feasible = false;
            for _ in 0..10 {
                let score = sequence.project_hard();
                println!("target blend stairs {stairs} height {height} hard score {score:?}");
                sequence.trace_named(stairs, "r5-target");
                if sequence.check("target blend") {
                    feasible = true;
                    break;
                }
            }
            passed &= feasible;
        }
    }
    assert!(passed, "no complete target-blending trajectory");
}
