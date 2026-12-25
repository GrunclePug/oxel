//! How a body turns that nobody holds.
use crate::{Quat, Vec3};

/// It turns no further than this in one go, rad.
const PIECE: f64 = 0.25;

/// First the turn `b`, then the turn `a`.
pub fn compose(a: Quat, b: Quat) -> Quat {
    let ([a, b, c, d], [x, y, z, w]) = (a, b);
    [
        d * x + a * w + b * z - c * y,
        d * y - a * z + b * w + c * x,
        d * z + a * y - b * x + c * w,
        d * w - a * x - b * y - c * z,
    ]
}
/// The turn about a vector, by its length in radians.
fn about(v: Vec3) -> Quat {
    let angle = v.iter().map(|v| v * v).sum::<f64>().sqrt();
    if angle == 0. {
        return [0., 0., 0., 1.];
    }
    let (s, c) = (angle * 0.5).sin_cos();
    let [x, y, z] = v.map(|v| v / angle * s);
    [x, y, z, c]
}

/// Turns a body on for `dt` seconds and gives its new turn and spin.
///
/// What it keeps meanwhile is its moment of momentum and not its spin. So `kept` tells
/// how fast it has to spin once it is turned like this, rad/s, in the axes in which its
/// turn counts. A body that tumbles fast takes several short steps, and each of them
/// asks halfway first, or it would gain energy.
pub fn tumble(
    mut turn: Quat,
    mut spin: Vec3,
    dt: f64,
    kept: impl Fn(Quat) -> Vec3,
) -> (Quat, Vec3) {
    let fast = spin.iter().map(|v| v * v).sum::<f64>().sqrt();
    let count = (fast * dt / PIECE).ceil().max(1.);
    let part = dt / count;
    let on = |turn: Quat, spin: Vec3, dt: f64| -> Quat {
        let q = compose(about(spin.map(|v| v * dt)), turn);
        let per = 1. / q.iter().map(|v| v * v).sum::<f64>().sqrt();
        q.map(|v| v * per)
    };
    for _ in 0..count as usize {
        let half = on(turn, spin, part / 2.);
        turn = on(turn, kept(half), part);
        spin = kept(turn);
    }
    (turn, spin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turned;

    /// A plate thrown up turns over and back again (Ashbaugh, Chicone and Cushman 1991).
    #[test]
    fn a_body_that_tumbles_keeps_its_energy_at_any_step() {
        let inertia = [1., 2., 3.];
        let back = |[x, y, z, w]: Quat| [-x, -y, -z, w];
        for (rate, off) in [(15., 1e-2), (60., 1e-3), (240., 1e-4)] {
            let first = [0.02, 4., 0.03];
            let held: Vec3 = std::array::from_fn(|i| first[i] * inertia[i]);
            let kept = |turn: Quat| {
                let own = turned(back(turn), held);
                turned(turn, std::array::from_fn(|i| own[i] / inertia[i]))
            };
            let energy = |spin: Vec3| (0..3).map(|i| 0.5 * spin[i] * held[i]).sum::<f64>();
            let (mut turn, mut spin) = ([0., 0., 0., 1.], first);
            let mut over = false;
            let mut worst = 0f64;
            for _ in 0..(20. * rate) as usize {
                (turn, spin) = tumble(turn, spin, 1. / rate, kept);
                over |= turned(back(turn), spin)[1] < -3.;
                worst = worst.max((energy(spin) / energy(first) - 1.).abs());
            }
            assert!(over, "it never turned over");
            assert!(
                worst < off,
                "its energy was off by {worst} at {rate} steps/s"
            );
        }
    }
}
