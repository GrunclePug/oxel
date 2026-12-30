//! What a standing tree bears, worked out by pulling it over slowly.
use crate::{beam::Chain, math::*, roots::*, soil::Ground, species::Tree};

/// Largest stress of the stem over what breaks it, at one moment of a pull at a
/// height, or under a wind on the whole crown that acts at that height.
pub fn strained(tree: &Tree, m: &Moment, rope: f64, wind: bool) -> f64 {
    const PARTS: usize = 20;
    let winch = (m.holds - m.leans) / rope;
    let (long, top) = (tree.crown_length(), if wind { tree.height } else { rope });
    let low = 1.3f64.min(0.5 * top);
    let step = (top - low) / PARTS as f64;
    // From the top down: what stands above, kg, and its moment about that height, kg m.
    let (mut above, mut arm) = (0., 0.);
    let mut take = |from: f64, to: f64, parts: usize| {
        let dz = (to - from) / parts as f64;
        for k in (0..parts).rev() {
            let z = from + k as f64 * dz;
            let own = tree.mass_between(z, z + dz);
            arm += (above + 0.5 * own) * dz;
            above += own;
        }
        (above, arm)
    };
    take(top, tree.height, 20);
    (0..PARTS)
        .rev()
        .map(|i| low + step * i as f64)
        .map(|z| {
            let load = if wind && tree.height - z < long {
                // The part of a triangular crown above this height.
                winch * (tree.height - z).powi(3) / (3. * long * long)
            } else {
                winch * (rope - z)
            };
            let (_, arm) = take(z, z + step, 6);
            (load + arm * m.gravity * m.angle.sin()) / tree.breaks_at(z)
        })
        .fold(0., f64::max)
}
/// Moment that holds at a rotation.
pub fn at(curve: &[Moment], angle: f64) -> f64 {
    let i = curve
        .partition_point(|m| m.angle < angle)
        .clamp(1, curve.len() - 1);
    let (a, b) = (curve[i - 1], curve[i]);
    a.holds + (b.holds - a.holds) * (angle - a.angle) / (b.angle - a.angle)
}
/// Stiffness of the ground at a small sway, N m/rad.
pub fn rocks(tree: &Tree, ground: &Ground) -> f64 {
    let angle = 0.25f64.to_radians();
    let p = ground.strata();
    let mut roots = Roots::grow(tree, ground, |_| p, &LAW);
    at(
        &pull_over(tree, &mut roots, 0.35 * tree.height, 0.02),
        angle,
    ) / angle
}
/// How strong a tree stands against the wind.
#[derive(Clone, Copy, Debug)]
pub struct Stands {
    /// Steady force at the height where the wind acts that fells it, N, with
    /// the weight of the leaning and bent tree taken off.
    pub force: f64,
    /// Whether its stem breaks before its roots give way.
    pub breaks: bool,
}
pub fn stands(tree: &Tree, ground: &Ground) -> Stands {
    stands_with(tree, ground, 1., 1.)
}
/// How strong a tree stands against the wind when wood strength and root grip are scaled.
pub fn stands_with(tree: &Tree, ground: &Ground, wood: f64, roots: f64) -> Stands {
    let arm = tree.wind(20., AIR)[1];
    let p = ground.strata();
    let law = Law {
        section: LAW.section * roots.max(1e-6),
        ..LAW
    };
    let most = tightest(tree, Roots::grow(tree, ground, |_| p, &law), arm);
    // The bent stem hangs over: what gravity adds to a deflection.
    let stiff = Chain::new(tree, 40, 1e15);
    let more = (stiff.period(ground.gravity) / stiff.period(0.)).powi(2);
    let winch = (most.holds - most.leans) / arm;
    let used = strained(tree, &most, arm, true) / wood.max(1e-6);
    Stands {
        force: (winch / more / used.max(1.)).max(0.),
        breaks: used > 1.,
    }
}
/// Steady wind that puts a force on the crown, m/s.
pub fn blows(tree: &Tree, force: f64) -> f64 {
    let (mut low, mut high) = (0., 200.);
    for _ in 0..50 {
        let mid = 0.5 * (low + high);
        if tree.wind(mid, AIR)[0] < force {
            low = mid
        } else {
            high = mid
        }
    }
    low
}
