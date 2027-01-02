//! What a standing tree bears, worked out by pulling it over slowly.
use crate::{beam::Chain, math::*, roots::*, soil::Ground, species::Tree};

/// Largest stress of the stem over what breaks it, at a moment of a pull or wind at a height.
pub fn strained(tree: &Tree, m: &Moment, rope: f64, wind: bool) -> f64 {
    const PARTS: usize = 20;
    let winch = (m.holds - m.leans) / rope;
    let (long, top) = (tree.crown_length(), if wind { tree.height } else { rope });
    let low = 1.3f64.min(0.5 * top);
    let step = (top - low) / PARTS as f64;
    // From the top down: what stands above, kg, and its moment there, kg m.
    let (mut above, mut arm) = (0., 0.);
    let mut take = |from: f64, to: f64, parts: usize| {
        let dz = (to - from) / parts as f64;
        for k in (0..parts).rev() {
            let z = from + k as f64 * dz;
            let own = tree.mass_between(z, z + dz);
            arm += (above + 0.5 * own) * dz;
            above += own;
        }
        arm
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
            (load + take(z, z + step, 6) * m.gravity * m.angle.sin()) / tree.breaks_at(z)
        })
        .fold(0., f64::max)
}
/// Moment that holds at a rotation.
pub fn at(curve: &[Moment], angle: f64) -> f64 {
    let i = curve.partition_point(|m| m.angle < angle);
    let i = i.clamp(1, curve.len() - 1);
    let (a, b) = (curve[i - 1], curve[i]);
    a.holds + (b.holds - a.holds) * (angle - a.angle) / (b.angle - a.angle)
}
/// Stiffness of the ground at a small sway, N m/rad.
pub fn rocks(tree: &Tree, ground: &Ground) -> f64 {
    let (angle, p) = (0.25f64.to_radians(), ground.strata());
    let mut roots = Roots::grow(tree, ground, |_| p, &LAW);
    let curve = pull_over(tree, &mut roots, 0.35 * tree.height, 0.02);
    at(&curve, angle) / angle
}
/// How strong a tree stands against the wind.
#[derive(Clone, Copy, Debug)]
pub struct Stands {
    /// Steady force where the wind acts that fells it, N, less the weight of the bent tree.
    pub force: f64,
    /// Whether its stem breaks before its roots give way.
    pub breaks: bool,
}
pub fn stands(tree: &Tree, ground: &Ground) -> Stands {
    stands_with(tree, ground, 1., 1.)
}
/// The same with so many times the strength of wood and of roots.
pub fn stands_with(tree: &Tree, ground: &Ground, wood: f64, roots: f64) -> Stands {
    let (arm, p) = (tree.wind(20., AIR)[1], ground.strata());
    let roots = Roots::grow(tree, ground, |_| p, &LAW.gripping(roots));
    let most = tightest(tree, roots, arm);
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
    halve(0., 200., 50, |speed| tree.wind(speed, AIR)[0] < force)[0]
}
