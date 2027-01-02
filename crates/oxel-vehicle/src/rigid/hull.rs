//! What of a vehicle is solid, and the metric shell of the licensed pickup in body
//! coordinates. The references
//! are the quantized Body mesh (Under, Arch, Glass, Bed_Liner, Chassis and
//! Paint_Sand_Satin). Volumes may overlap: use the first intersection of
//! their union, never a separate reaction for every part.

use super::Build;
use oxel_systems::{
    math::*,
    pieces::{Gives, Meets, Piece, Pieces, Shape},
};

/// [minimum, maximum] bounds for swept parcel contact. Origin is the sprung
/// body reference, Y up, Z forward. The front and rear arches leave the
/// rotating tyres exposed. Glass is closed, the top of the bed is open.
pub const HULL_BOXES: &[[[f64; 3]; 2]] = &[
    // The floor of the bed in one piece, or a load trips over the seams, with the
    // underfloor and the sills between wheel arches.
    [[-0.645, -0.18, -2.19], [0.645, 0.057, -0.80]],
    [[-0.645, -0.313, -1.84], [0.645, 0.05, -0.80]],
    [[-0.645, -0.313, -0.80], [0.645, 0.017, 2.02]],
    [[-0.971, -0.313, -0.80], [0.971, 0.60, 0.80]],
    // Glazing, inclined windscreen approximation and rounded cab roof.
    [[-0.930, 0.58, -0.603], [0.930, 0.90, 0.595]],
    [[-0.875, 0.90, -0.601], [0.875, 1.11, 0.50]],
    [[-0.836, 1.11, -0.598], [0.836, 1.29, 0.405]],
    [[-0.808, 1.29, -0.595], [0.808, 1.374, 0.370]],
    // Roll rails and light bar.
    [[-0.730, 1.37, -0.573], [-0.678, 1.515, 0.130]],
    [[0.678, 1.37, -0.573], [0.730, 1.515, 0.130]],
    [[-0.730, 1.37, 0.130], [0.730, 1.458, 0.319]],
    // Front clip, wheel arch caps, nose and bumper.
    [[-0.645, 0.017, 0.80], [0.645, 0.57, 2.02]],
    [[-0.993, 0.255, 0.80], [0.993, 0.54, 1.84]],
    [[-0.965, -0.225, 1.84], [0.965, 0.49, 2.065]],
    [[-0.950, -0.20, 2.065], [0.950, 0.04, 2.28]],
    // Behind the rear wheels the body closes the arches from the bed down to the
    // sills. Its lower side rises toward the bumper.
    [[-0.975, -0.313, -1.93], [0.975, 0.05, -1.82]],
    [[-0.975, -0.235, -2.06], [0.975, 0.05, -1.93]],
    [[-0.975, -0.18, -2.19], [0.975, 0.05, -2.06]],
    [[-1., 0.05, -2.19], [-0.82, 0.245, -1.82]],
    [[0.82, 0.05, -2.19], [1., 0.245, -1.82]],
    // Side panels, wheelhouses with their inner and end walls, tailgate and bumper.
    [[-1., 0.245, -2.19], [-0.85, 0.592, -0.80]],
    [[0.85, 0.245, -2.19], [1., 0.592, -0.80]],
    [[-0.85, 0.245, -1.84], [-0.645, 0.379, -0.80]],
    [[0.645, 0.245, -1.84], [0.85, 0.379, -0.80]],
    [[-0.645, 0.057, -1.84], [-0.585, 0.36, -0.80]],
    [[0.585, 0.057, -1.84], [0.645, 0.36, -0.80]],
    [[-1., 0.05, -1.84], [-0.645, 0.245, -1.765]],
    [[0.645, 0.05, -1.84], [1., 0.245, -1.765]],
    [[-0.982, -0.22, -2.278], [0.982, 0.56, -2.19]],
    [[-0.95, -0.17, -2.49], [0.95, 0.035, -2.278]],
];
/// What of the pickup is solid.
pub fn pieces() -> Pieces {
    super::pickup::pickup().pieces()
}
impl Build {
    /// The shell and the wheels where they are when it stands, from the body reference.
    /// A standing tree finds one box below the belt, one above and a ball for each tyre,
    /// so a blow that spans several panels feels the front's stiffness once. Loose wood
    /// meets the individual panels and the wheels as they move.
    pub fn pieces(&self) -> Pieces {
        self.solids(self.shell(false))
    }
    /// The same while nobody sits on it. The last part of the shell of a motorcycle is its
    /// rider. Left there on one that lies on its side they were in the way of whoever wanted
    /// to pick it up, and lay on whoever was under it.
    pub fn pieces_alone(&self) -> Pieces {
        self.solids(self.shell(true))
    }
    pub(super) fn shell(&self, empty: bool) -> &[[Vec3; 2]] {
        let rider = usize::from(empty && self.rider.is_some());
        &self.body.shell[..self.body.shell.len() - rider]
    }
    fn solids(&self, shell: &[[Vec3; 2]]) -> Pieces {
        let around = |above: bool| {
            let shell = shell.iter();
            let parts = shell
                .filter(|b| (b[0][1] >= self.body.belt) == above)
                .copied();
            let ends = |a: [Vec3; 2], b: [Vec3; 2]| {
                [
                    std::array::from_fn(|k| a[0][k].min(b[0][k])),
                    std::array::from_fn(|k| a[1][k].max(b[1][k])),
                ]
            };
            let all = parts.reduce(ends)?;
            Some(Piece::block(all).gives(Gives::SHEET).meets(Meets::TRUNKS))
        };
        let shell = shell.iter().map(|b| {
            Piece::block(*b)
                .gives(Gives::SHEET)
                .meets(Meets::BODIES.and(Meets::GRAINS))
        });
        let hubs = || {
            let stands = |m: &crate::build::Mount| add(m.at, scale(m.way, m.spring.stands));
            self.mounts.iter().map(move |m| (stands(m), m.tyre))
        };
        let wheels = hubs().map(|(at, tyre)| {
            Piece::new(Shape::Cylinder {
                radius: tyre.radius,
                half: 0.5 * tyre.width,
            })
            .turned(turn(Z, std::f64::consts::FRAC_PI_2))
            .gives(Gives::TYRE)
            .meets(Meets::BODIES.and(Meets::GRAINS))
            .at(at)
        });
        let balls = hubs().map(|(at, tyre)| {
            Piece::new(Shape::ball(tyre.radius))
                .at(at)
                .gives(Gives::TYRE)
                .meets(Meets::TRUNKS)
        });
        Pieces::new(
            shell
                .chain(wheels)
                .chain(around(false))
                .chain(around(true))
                .chain(balls),
        )
    }
}
/// The same in two boxes for whoever asks what the pickup keeps the rain off: its
/// body from the sills up to its doors, and its cab above that.
pub const ROOFS: [[[f64; 3]; 2]; 2] = [
    [[-1., -0.313, -2.49], [1., 0.6, 2.28]],
    [[-0.93, 0.6, -0.603], [0.93, 1.374, 0.595]],
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_roofs_lie_over_all_of_the_hull() {
        // The light bar and its rails keep nothing dry.
        for [low, high] in HULL_BOXES.iter().filter(|b| b[1][1] < 1.4) {
            for (x, z) in [(low[0], low[2]), (high[0], high[2])] {
                let over = |[a, b]: &[[f64; 3]; 2]| {
                    a[0] <= x && x <= b[0] && a[2] <= z && z <= b[2] && b[1] >= high[1] - 0.001
                };
                assert!(ROOFS.iter().any(over), "{low:?} to {high:?}");
            }
        }
    }
}
