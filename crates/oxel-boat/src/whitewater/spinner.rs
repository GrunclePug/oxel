//! Anything that turns and works on the water by thin blades: a propeller, a
//! paddle wheel, the lugs of a tyre. No cell sees the shape of a blade. Its load
//! is laid into the water along the way of each section, so the water gets the
//! impulse that the body felt, and the sheets and vortices behind the blades
//! follow from where it lies.
use crate::whitewater::block::Block;
use std::f64::consts::{PI, TAU};

/// A ring of the blades, `wide` along the span and with its middle at `r`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Section {
    pub r: f64,
    pub wide: f64,
    /// Force on the water over its density, m⁴/s², of all blades together:
    /// against the axis, and along the way of the blade.
    pub force: [f64; 2],
    /// Power over density that the skin of the blades loses to eddies, m⁵/s³,
    /// and the momentum thickness of the wake of one blade, m: half its chord
    /// times its drag coefficient.
    pub lost: f64,
    pub wake: f64,
    /// Air that the hollows behind the blades draw down, m³/s.
    pub air: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Spinner {
    /// Middle at the start of the step, and its velocity.
    pub hub: [f64; 3],
    pub velocity: [f64; 3],
    /// Direction of the thrust, and where blade 0 stands at a turn of 0.
    pub axis: [f64; 3],
    pub up: [f64; 3],
    /// Radians at the start, and radians per second, positive clockwise when
    /// one looks along the axis.
    pub turn: f64,
    pub spin: f64,
    pub count: usize,
    pub sections: Vec<Section>,
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn sum(parts: [(f64, [f64; 3]); 3]) -> [f64; 3] {
    std::array::from_fn(|k| parts.iter().map(|(s, v)| s * v[k]).sum())
}

impl Spinner {
    pub fn radius(&self) -> f64 {
        self.sections
            .iter()
            .map(|s| s.r + 0.5 * s.wide)
            .fold(0., f64::max)
    }
    /// Wakes the tiles that the blades need between two moments.
    pub fn wake(&self, block: &mut Block, from: f64, to: f64) {
        let reach = self.radius() + 3. * block.cell;
        for t in [from, to] {
            let hub: [f64; 3] = std::array::from_fn(|k| self.hub[k] + self.velocity[k] * t);
            block.wake(hub[0], hub[2], reach);
        }
    }
    /// Lays what the blades do between two moments, in seconds from the start,
    /// into the water.
    pub fn lay(&self, block: &mut Block, from: f64, to: f64) {
        self.wake(block, from, to);
        let dt = to - from;
        let side = cross(self.axis, self.up);
        // The same stroke gives the same eddies.
        let mut seed = Seed(
            self.turn.to_bits()
                ^ self.hub[2].to_bits().rotate_left(17)
                ^ from.to_bits().rotate_left(31),
        );
        type Impulse = ([f64; 3], [f64; 3]);
        let (mut pushes, mut eddies): (Vec<Impulse>, Vec<Impulse>) = (vec![], vec![]);
        let along = self.velocity.iter().map(|v| v * v).sum::<f64>().sqrt();
        for s in &self.sections {
            let way = (self.spin * s.r).hypot(along) * dt;
            let parts = (way / (0.5 * block.cell)).ceil().max(1.) as usize;
            let wide = (s.wide / (0.7 * block.cell)).ceil().max(1.) as usize;
            let each = dt / (self.count * parts * wide) as f64;
            // Only what is under water takes and gives anything.
            let [sin, cos] = [side[1] * s.r, self.up[1] * s.r];
            let most = sin.hypot(cos);
            let middle: f64 = self.hub[1] + self.velocity[1] * 0.5 * (from + to);
            let under = if middle + most <= 0. {
                1.
            } else {
                (-middle / most.max(1e-9)).clamp(-1., 1.).asin() / PI + 0.5
            };
            if under < 0.02 {
                continue;
            }
            let each = each / under;
            let kept = s.lost * (0.5 * s.wake / block.cell).min(1.);
            for part in 0..parts {
                let t = from + dt * (part as f64 + 0.5) / parts as f64;
                let hub: [f64; 3] = std::array::from_fn(|k| self.hub[k] + self.velocity[k] * t);
                for blade in 0..self.count {
                    let a = self.turn + self.spin * t + TAU * blade as f64 / self.count as f64;
                    let (sin, cos) = a.sin_cos();
                    let round = self.spin.signum();
                    // Against the axis, and with the blade.
                    let push = [-s.force[0] * each, s.force[1] * each * round];
                    let push = sum([
                        (push[0], self.axis),
                        (-push[1] * sin, self.up),
                        (push[1] * cos, side),
                    ]);
                    for ring in 0..wide {
                        let r = s.r + s.wide * ((ring as f64 + 0.5) / wide as f64 - 0.5);
                        let at = sum([(1., hub), (r * cos, self.up), (r * sin, side)]);
                        if at[1] > 0. && under < 1. {
                            continue;
                        }
                        if s.air > 0. {
                            block.blow(at, 0, s.air * each);
                        }
                        pushes.push((at, push));
                        if s.lost > 0. {
                            // The wake of a blade starts far thinner than a cell. When it
                            // has grown to a cell, its deficit over the speed of the
                            // blade is its momentum thickness over its width, and with
                            // it goes the share of the lost power that still moves
                            // (plane wakes, Pope 2000, 5.4.2). The rest is heat by then.
                            //
                            // An impulse j that is spread over the water of
                            // SPREAD cells gives it the energy j² / 2 volume.
                            let size =
                                (2. * PRESSED * kept * each * SPREAD * block.cell.powi(3)).sqrt();
                            eddies.push((at, seed.way().map(|v| v * size)));
                        }
                    }
                }
            }
        }
        // They move water about but push it nowhere.
        let mean: [f64; 3] = std::array::from_fn(|k| {
            eddies.iter().map(|e| e.1[k]).sum::<f64>() / eddies.len().max(1) as f64
        });
        pushes.extend(
            eddies
                .into_iter()
                .map(|(at, j)| (at, std::array::from_fn(|k| j[k] - mean[k]))),
        );
        block.push(&pushes);
    }
}

/// Cells over which an impulse is spread: 1 / 0.55 along each axis.
const SPREAD: f64 = 6.;
/// The pressure takes a third of a push without order, so it gets more by that.
const PRESSED: f64 = 1.5;

/// Numbers without order, the same on every machine (splitmix64).
struct Seed(u64);
impl Seed {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    /// A direction, all of them equally likely.
    fn way(&mut self) -> [f64; 3] {
        let y = 2. * self.next() - 1.;
        let (sin, cos) = (TAU * self.next()).sin_cos();
        let r = (1. - y * y).max(0.).sqrt();
        [r * cos, y, r * sin]
    }
}
