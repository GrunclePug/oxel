//! The tank calibration measures total pressure drag. A hydraulic solve
//! also supplies a horizontal reaction on the displaced waterline. Estimate
//! that part at the current surface and use only the unresolved resistance
//! in the local contact solve. The grid still applies its actual substep
//! integral, including any assisting or transverse wave impulse.
use super::*;
use crate::Standing;

/// A column of the water as it was before a body took room in it.
#[derive(Clone, Copy)]
struct Before {
    x: f64,
    z: f64,
    was: Standing,
}
impl Before {
    /// Whether it is the column at a place. The same middle comes out of two sums with
    /// another last digit.
    fn is_at(&self, x: f64, z: f64, dx: f64) -> bool {
        (self.x - x).abs() < 0.5 * dx && (self.z - z).abs() < 0.5 * dx
    }
}

/// Force on newly excluded volume per density and common face length. What a body
/// pushes away in one column acts on the faces to the four beside it. Between two
/// columns that it has pushed in, only the first and the last pressure count,
/// whatever came between them.
fn reaction(terrain: &mut impl WaterDomain, pushed: &[Before], dx: f64) -> V {
    let mut sum = [0.; 3];
    for (i, cell) in pushed.iter().enumerate() {
        let Some((c, _)) = terrain.water_cell(cell.x, cell.z) else {
            continue;
        };
        let here = c.standing();
        for (axis, dir) in [(0, -1.), (0, 1.), (2, -1.), (2, 1.)] {
            let (x, z) = if axis == 0 {
                (cell.x + dir * dx, cell.z)
            } else {
                (cell.x, cell.z + dir * dx)
            };
            let other = pushed.iter().position(|p| p.is_at(x, z, dx));
            if other.is_some_and(|j| j < i) {
                continue;
            }
            let Some((c, _)) = terrain.water_cell(x, z) else {
                continue;
            };
            let there = c.standing();
            let was = other.map_or(there, |j| pushed[j].was);
            let [new, prior] =
                [(here, there), (cell.was, was)].map(|(a, b)| crate::standing_pressure(&a, &b).0);
            sum[axis] += dir * (new - prior);
        }
    }
    sum
}

/// The room that one patch of a body takes in the columns around it. Notes in
/// `pushed` what they were like.
fn push(terrain: &mut impl WaterDomain, p: &Patch, pushed: &mut Vec<Before>) {
    let grid = terrain.water_lattice();
    let points = lattice(grid, p.site);
    let mut weight = 0.;
    for [x, w, z] in points {
        if w > 0.
            && terrain
                .water_cell(x, z)
                .is_some_and(|(c, _)| submerged(c, p.measured_inflow))
        {
            weight += w;
        }
    }
    if weight <= 0. {
        return;
    }
    for [x, w, z] in points {
        if w <= 0. {
            continue;
        }
        let Some((c, area)) = terrain.water_cell(x, z) else {
            continue;
        };
        if !submerged(c, p.measured_inflow) {
            continue;
        }
        let was = c.standing();
        let added = p.volume * (w / weight) / area;
        if added <= 0. {
            continue;
        }
        c.displacement += added;
        // When a bank blocks the gauges, the local liquid depth
        // already excludes the previous body volume. Reconstruct the
        // incident stage before adding this pass's new occupancy.
        let level = if p.measured_inflow {
            p.site[1] - p.lever[1]
                + p.head
                + p.grade * (p.side[2] * p.lever[0] - p.side[0] * p.lever[2])
        } else {
            c.water.bed + c.water.depth + c.previous_displacement
        };
        c.displacement_level_m = Some(match was.level {
            Some(old) if was.body > 0. => old + (level - old) * (added / c.displacement),
            _ => level,
        });
        // The pressure correction has already been applied when a
        // bank blocks the gauges. Such columns never enter the sum.
        if !p.measured_inflow {
            continue;
        }
        let whole = grid.is_some_and(|g| (g[2] * g[2] - area).abs() < 1e-12 * area);
        if whole && !pushed.iter().any(|p| p.is_at(x, z, area.sqrt())) {
            pushed.push(Before { x, z, was });
        }
    }
}

pub(super) fn occupy(terrain: &mut impl WaterDomain, active: &[Patch], dt: f64) -> f64 {
    let mut pushed = Vec::with_capacity(24);
    active
        .iter()
        .filter(|p| p.measured_inflow)
        .for_each(|p| push(terrain, p, &mut pushed));
    let drag = active
        .iter()
        .fold([0.; 3], |sum, p| add(sum, add(p.drag, p.axial_drag)));
    let square = dot(drag, drag);
    let mut wave = [0.; 3];
    if let Some([.., dx]) = terrain.water_lattice().filter(|_| square > 0.) {
        wave = mul(reaction(terrain, &pushed, dx), dx);
    }
    // A crop edge or a dry bank supplies only a one-sided load.
    // That static force is not a wave-drag measurement.
    active
        .iter()
        .filter(|p| !p.measured_inflow)
        .for_each(|p| push(terrain, p, &mut pushed));
    if square <= 0. {
        return 1.;
    }
    // A following wave may push, but cannot manufacture dissipative drag.
    // Never reverse a pressure vector or introduce a spurious axle torque.
    (1. + WATER_DENSITY * dt * dot(wave, drag) / square).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nine by nine columns on a slope.
    struct Pool(Vec<Column>);
    const DX: f64 = 9. / 64.;
    impl WaterDomain for Pool {
        fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
            let [i, j] = [x, z].map(|v| (v / DX).round());
            let inside = |v: f64| (0. ..9.).contains(&v);
            (inside(i) && inside(j)).then(|| (&mut self.0[j as usize * 9 + i as usize], DX * DX))
        }
        fn water_lattice(&self) -> Option<V> {
            Some([0., 0., DX])
        }
    }

    /// The sum over the faces is that of all the small steps on the way.
    #[test]
    fn the_wave_is_what_every_single_push_adds_up_to() {
        let mut pool = Pool(vec![Column::default(); 81]);
        for (i, c) in pool.0.iter_mut().enumerate() {
            c.water.bed = 0.01 * (i % 9) as f64 + 0.03 * ((i * 7) % 5) as f64;
            c.water.depth = 0.5 - 0.7 * c.water.bed;
        }
        let patches: Vec<_> = (0..40)
            .map(|k| Patch {
                site: [
                    DX * (3. + 0.07 * k as f64),
                    0.3,
                    DX * (3.5 + ((k * 13) % 10) as f64 * 0.15),
                ],
                volume: 2e-5 * (k + 1) as f64,
                head: 0.2,
                measured_inflow: true,
                ..Default::default()
            })
            .collect();
        let (mut sum, mut all) = ([0.; 3], Vec::new());
        let mut single = Pool(pool.0.clone());
        for p in &patches {
            let mut one = Vec::new();
            push(&mut single, p, &mut one);
            sum = add(sum, reaction(&mut single, &one, DX));
            push(&mut pool, p, &mut all);
        }
        let whole = reaction(&mut pool, &all, DX);
        assert!(norm(whole) > 1e-3, "{whole:?}");
        assert!(
            norm(add(whole, mul(sum, -1.))) < 1e-9 * norm(whole),
            "{whole:?} for {sum:?}"
        );
    }
}
