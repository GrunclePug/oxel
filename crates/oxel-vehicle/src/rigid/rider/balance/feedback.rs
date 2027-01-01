//! Roll, roll rate, lateral speed, yaw rate and front wheel course.
//! The inputs are course rate, a signed couple from a boot and,
//! when the front skids, a shift of the rider's weight.
//! Work in units of each variable's tolerable excursion. The cost per second
//! is then the sum of their squares.
use std::array::from_fn;

const N: usize = 5;
const ALL: usize = N + 2;
type Row<const C: usize = ALL> = [f64; C];
pub(super) type Model<const C: usize = ALL> = [Row<C>; N];
type Cost<const C: usize> = [Row<C>; C];
type Value = [[f64; N]; N];

#[derive(Default)]
pub(super) struct Action {
    pub request: [f64; 2],
    exchange: [f64; 2],
    third: Option<Shift>,
}

struct Shift {
    // Conditional minimum and cost on a face of the input box.
    target: [f64; 3],
    hands: [f64; 4],
    foot: [f64; 4],
    units: [f64; 3],
}

impl Shift {
    fn optimum(&self, [rate, press]: [f64; 2]) -> f64 {
        let [free, hand, boot] = self.target;
        free - hand * rate - boot * press
    }

    fn fixed(&self, at: f64) -> Action {
        let [hand, a, b, x] = self.hands;
        let [leg, _, c, y] = self.foot;
        let [u, v, _] = self.units;
        pair(hand + x * at, leg + y * at, a, b, c, [u, v])
    }
}

impl Action {
    /// Minimize the cost of the part the rider cannot do. Holding u
    /// on a stop, the least costly change in b is −Hbu Δu/Hbb, and
    /// conversely. With H positive definite the two slopes multiply to
    /// less than one. If both bounds cut the request at most one of
    /// those corrections can take an input back inside the box.
    fn pair(&self, hands: [f64; 2], boot: [f64; 2]) -> [f64; 2] {
        let [u, b] = self.request;
        let du = u.clamp(hands[0], hands[1]) - u;
        let db = b.clamp(boot[0], boot[1]) - b;
        [
            (u - self.exchange[0] * db).clamp(hands[0], hands[1]),
            (b - self.exchange[1] * du).clamp(boot[0], boot[1]),
        ]
    }
    /// Minimize over the trunk first. If the solution is out of
    /// reach, the constrained minimum is on that face: the cost
    /// minimized over the hand and foot box is convex in the shift.
    pub fn within(&self, hands: [f64; 2], boot: [f64; 2]) -> [f64; 2] {
        let pair = self.pair(hands, boot);
        if let Some(s) = &self.third {
            let at = s.optimum(pair);
            if at.abs() > 1. {
                return s.fixed(at.signum()).pair(hands, boot);
            }
        }
        pair
    }

    pub fn shift(&self, rate: f64, press: f64) -> f64 {
        self.third
            .as_ref()
            .map_or(0., |s| s.units[2] * s.optimum([rate, press]).clamp(-1., 1.))
    }
}

fn unit(i: usize, j: usize) -> f64 {
    f64::from(u8::from(i == j))
}

/// With x' = Ax + Bu, the implicit midpoint is
/// (I − hA/2)⁻¹ [I, input B] [x, u]. Keep the full map to charge both
/// state and control at the midpoint, even on very stiff tyres.
fn midpoint<const C: usize>(model: &Model<C>, half: f64, input: f64) -> Option<Model<C>> {
    let mut a: [[f64; N]; N] = from_fn(|i| from_fn(|j| unit(i, j) - half * model[i][j]));
    let mut map: Model<C> = from_fn(|i| {
        from_fn(|j| {
            if j < N {
                unit(i, j)
            } else {
                input * model[i][j]
            }
        })
    });
    for i in 0..N {
        let mut pivot = i;
        for j in i + 1..N {
            if a[j][i].abs() > a[pivot][i].abs() {
                pivot = j;
            }
        }
        a.swap(i, pivot);
        map.swap(i, pivot);
        if a[i][i].abs() < 1e-10 {
            return None;
        }
        let scale = 1. / a[i][i];
        a[i] = a[i].map(|x| x * scale);
        map[i] = map[i].map(|x| x * scale);
        for j in 0..N {
            if j != i {
                let factor = a[j][i];
                for k in i + 1..N {
                    a[j][k] -= factor * a[i][k];
                }
                for k in 0..C {
                    map[j][k] -= factor * map[i][k];
                }
            }
        }
    }
    Some(map)
}

/// Charge the new state for one more step, then minimize over the two
/// inputs by completing the square twice. R = I keeps both divisors positive.
fn extend<const C: usize>(stage: &Cost<C>, next: &Model<C>, value: &Value) -> Value {
    let mut cost = *stage;
    for (i, row) in value.iter().enumerate() {
        let later: Row<C> = from_fn(|j| (0..N).map(|k| row[k] * next[k][j]).sum());
        for (j, line) in cost.iter_mut().enumerate() {
            for k in j..C {
                line[k] += next[i][j] * later[k];
            }
        }
    }
    if C > ALL {
        let last = C - 1;
        for j in 0..last {
            let cut = cost[j][last] / cost[last][last];
            for k in j..last {
                cost[j][k] -= cut * cost[k][last];
            }
        }
    }
    let turn = 1. / cost[N][N];
    let both = cost[N][N + 1] * turn;
    let press = 1. / (cost[N + 1][N + 1] - cost[N][N + 1] * both);
    let leg: [f64; N] = from_fn(|i| cost[i][N + 1] - cost[i][N] * both);
    let mut p = [[0.; N]; N];
    for i in 0..N {
        for j in i..N {
            p[i][j] = cost[i][j] - cost[i][N] * turn * cost[j][N] - leg[i] * press * leg[j];
            p[j][i] = p[i][j];
        }
    }
    p
}

/// Integrate the future cost in steps of h. For the first effort, use
/// the time t for which the rider has to commit to a pressure. Steering
/// alone can be changed every substep, the continuous limit t → 0.
pub(super) fn command<const C: usize>(
    model: Model<C>,
    scale: Row<C>,
    h: f64,
    t: f64,
    error: [f64; N],
) -> Action {
    // For free roll φ″ = k φ the midpoint inverse has denominator
    // 1 − k h²/4. Keep at least half, even when a steep bank on an
    // unloaded wheel makes the free mode much faster than usual.
    let h = h.min((2. / model[1][0].max(0.)).sqrt());
    let t = t.min(h);
    let model: Model<C> = from_fn(|i| from_fn(|j| model[i][j] * scale[j] / scale[i]));
    let Some(mid) = midpoint(&model, 0.5 * h, 0.5 * h) else {
        return Action::default();
    };
    let stage: Cost<C> = from_fn(|i| {
        from_fn(|j| {
            (if i >= N { unit(i, j) } else { 0. })
                + mid.iter().map(|row| row[i] * row[j]).sum::<f64>()
        })
    });
    let next = from_fn(|i| from_fn(|j| 2. * mid[i][j] - unit(i, j)));
    let mut p = from_fn(|i| from_fn(|j| stage[i][j]));
    // Six fall times. No state or response waits for this horizon.
    for _ in 0..12 {
        p = extend(&stage, &next, &p);
    }
    let x = from_fn(|i| error[i] / scale[i]);
    let Some(map) = midpoint(&model, 0.5 * t, 1.) else {
        return Action::default();
    };
    first(&map, p, x, h, t, scale)
}

/// For [G,C] = (I − tA/2)⁻¹[I,B] the midpoint is m = Gx + tCu/2,
/// the next state n = 2m − x. Differentiate |m|² + |u|² + h nᵀPn/t.
/// The half gradient is u + Cᵀ(t m/2 + h Pn), finite even at t = 0.
/// Solve it and price any missing force with the very same Hessian.
fn first<const C: usize>(
    map: &Model<C>,
    p: Value,
    x: [f64; N],
    h: f64,
    t: f64,
    scale: Row<C>,
) -> Action {
    let m: [f64; N] = from_fn(|i| (0..N).map(|j| map[i][j] * x[j]).sum());
    let gradient = |i: usize| {
        let mut row = [0.; 4];
        for k in 0..N {
            let arm = map[k][N + i];
            row[0] += arm
                * (0.5 * t * m[k] + h * (0..N).map(|j| p[k][j] * (2. * m[j] - x[j])).sum::<f64>());
            for l in 0..C - N {
                let c = map[k][N + l];
                let later: f64 = (0..N).map(|j| p[k][j] * map[j][N + l]).sum();
                row[1 + l] += arm * t * (0.25 * t * c + h * later);
            }
        }
        row[1 + i] += 1.;
        row
    };
    let hands = gradient(0);
    let foot = gradient(1);
    let [hand, a, b, x] = hands;
    let [leg, _, c, y] = foot;
    let units = [scale[N], scale[N + 1]];
    if C == ALL {
        return pair(hand, leg, a, b, c, units);
    }
    let [hip, _, _, z] = gradient(2);
    let mut action = pair(
        hand - x * hip / z,
        leg - y * hip / z,
        a - x * x / z,
        b - x * y / z,
        c - y * y / z,
        units,
    );
    let [u, v] = units;
    action.third = Some(Shift {
        target: [-hip / z, x / (z * u), y / (z * v)],
        hands,
        foot,
        units: [u, v, scale[C - 1]],
    });
    action
}

fn pair(hand: f64, leg: f64, a: f64, b: f64, c: f64, [u, v]: [f64; 2]) -> Action {
    let press = (b * hand / a - leg) / (c - b * b / a);
    let turn = -(hand + b * press) / a;
    Action {
        request: [turn * u, press * v],
        exchange: [b / a * u / v, b / c * v / u],
        third: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_boot_and_trunk_obey_the_same_cost_on_every_face() {
        let identity = from_fn(|i| from_fn(|j| unit(i, j)));
        let controls = [[1., 0., 2.], [1., 1., -1.], [0., 2., 1.], [0.; 3], [0.; 3]];
        let map: Model<8> = from_fn(|i| {
            from_fn(|j| {
                if j < N {
                    unit(i, j)
                } else {
                    controls[i][j - N]
                }
            })
        });
        let bounds = [[-0.5, 0.75], [-1., 0.], [-1., 1.]];
        for a in [-10., 0., 10.] {
            for b in [-2., 0.3, 2.] {
                let x = [a, b, 0.75, 0., 0.];
                let action = first(&map, identity, x, 1., 0.5, [1.; 8]);
                let [u, v] = action.within(bounds[0], bounds[1]);
                let best = [u, v, action.shift(u, v)];
                // Project one gradient step onto the box. At the
                // optimum each coordinate must come back unchanged.
                for j in 0..3 {
                    let mut gradient = best[j];
                    for i in 0..N {
                        let d = (0..3).map(|k| controls[i][k] * best[k]).sum::<f64>();
                        gradient += controls[i][j] * (1.25 * x[i] + 0.5625 * d);
                    }
                    let [lo, hi] = bounds[j];
                    assert!((best[j] - (best[j] - gradient).clamp(lo, hi)).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn a_fast_fall_can_put_the_midpoint_on_a_pole() {
        let mut model = [[0.; ALL]; N];
        model[0][1] = 1.;
        model[1][0] = 144.;
        model[1][6] = -1. / 36.;
        model[4][5] = 1.;
        // 12 rad/s times 1/12 s is exactly one. The unshortened
        // interval would leave the rider asking for no pressure.
        let s = [0.03, 0.3, 0.8, 0.4, 0.25, 2., 320.];
        let x = [0.12, 0.2, 0., 0., 0.];
        let a = command(model, s, 1. / 6., 0.08, x);
        assert!(a.request[1].is_finite() && a.request[1] > 0.);
    }

    #[test]
    fn no_feasible_change_would_reduce_the_cost_at_a_stop() {
        // Directly check the optimality conditions, including a change
        // in the sign of the steering response when the tyre locks.
        for cross in [-1.9, 0., 1.9] {
            for rate in [-3., 0., 3.] {
                for pressure in [-1., 0.5, 2.] {
                    let action = Action {
                        request: [rate, pressure],
                        exchange: [cross, cross / 4.],
                        third: None,
                    };
                    let [u, b] = action.within([-1., 1.], [0., 1.]);
                    let du = u - rate;
                    let db = b - pressure;
                    let hand = du + cross * db;
                    let boot = cross * du + 4. * db;
                    assert!((u - (u - hand).clamp(-1., 1.)).abs() < 1e-12);
                    assert!((b - (b - boot).clamp(0., 1.)).abs() < 1e-12);
                }
            }
        }
    }

    /// x' = x − u − v. With unit costs the stabilizing continuous
    /// solution of 1 + 2P − 2P² = 0 requests P x on each control.
    #[test]
    fn two_independent_inputs_share_a_fall() {
        let mut model = [[0.; ALL]; N];
        model[0] = [1., 0., 0., 0., 0., -1., -1.];
        let x = [1., 0., 0., 0., 0.];
        let action = command(model, [1.; ALL], 0.5, 0., x);
        let [turn, push] = action.request;
        assert!((turn - (1. + 3_f64.sqrt()) / 2.).abs() < 1e-6);
        assert!((turn - push).abs() < 1e-10);
        // With a held command the same gain acts on the midpoint.
        let t = 0.08;
        let held = command(model, [1.; ALL], 0.5, t, x);
        let [u, b] = held.request;
        let mid = (1. - 0.5 * t * (u + b)) / (1. - 0.5 * t);
        assert!((u - mid * turn).abs() < 1e-6);
        assert!((u - b).abs() < 1e-10);
        // For an instantaneous command the Hessian is I. A
        // constraint on one input cannot change the other yet.
        assert_eq!(action.within([-1., 1.], [0., 2.]), [1., push]);
        let [limited, more] = held.within([-1., 1.], [0., 2.]);
        assert_eq!(limited, 1.);
        assert!(more > b && more < 2.);
        let mid = (1. - 0.5 * t * (limited + more)) / (1. - 0.5 * t);
        let slope = (0.5 * t * mid + turn * (2. * mid - 1.)) / (1. - 0.5 * t);
        assert!((more - slope).abs() < 1e-6);
        // Once the foot is out of reach the other input has to do more.
        model[0][6] = 0.;
        let [alone, none] = command(model, [1.; ALL], 0.5, 0., x).request;
        assert!((alone - (1. + 2_f64.sqrt())).abs() < 1e-6);
        assert_eq!(none, 0.);
    }
}
