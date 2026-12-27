use crate::atlas::TILE as PITCH;
const MAX_TILES: u32 = 16;
const MAX_REACH: f64 = MAX_TILES as f64 * PITCH;
const SKY: f64 = 10_000.;

oxel_systems::params! {
    /// Inclusive distances in metres from a simulation centre to a sample.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Reach {
        /// East and west along the surface.
        pub x: f64 = 0., "x" [0.0..=MAX_REACH, "m", PITCH];
        /// North and south along the surface.
        pub z: f64 = 0., "z" [0.0..=MAX_REACH, "m", PITCH];
        /// How far above the player. At the maximum, ignore this limit.
        pub above: f64 = SKY, "above" [0.0..=SKY, "m", 1.];
        /// How far below the player. At the maximum, ignore this limit.
        pub below: f64 = SKY, "below" [0.0..=SKY, "m", 1.];
    }
}

impl Reach {
    fn across(tiles: u32) -> Self {
        let radius = f64::from(tiles) * PITCH;
        Self {
            x: radius,
            z: radius,
            ..Self::default()
        }
    }

    fn covers(&self, [x, y, z]: [f64; 3]) -> bool {
        x.abs() <= self.x
            && z.abs() <= self.z
            && (self.above == SKY || y <= self.above)
            && (self.below == SKY || -y <= self.below)
    }
}

oxel_systems::params! {
    /// A four-step ladder on the 16-cell lattice. The finest matching row
    /// wins even where ranges cross. Equal ranges can skip a step altogether.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Resolution {
        /// Use a single full-resolution grid within reach when switched off.
        pub adaptive: bool = true, "adaptive";
        /// One sample per cell.
        pub fine: Reach = Reach::across(3), "fine";
        /// One sample every two cells along each axis.
        pub half: Reach = Reach::across(5), "half";
        /// One sample every four cells along each axis.
        pub quarter: Reach = Reach::across(7), "quarter";
        /// One sample every eight cells along each axis.
        pub eighth: Reach = Reach::across(9), "eighth";
    }
}

impl Resolution {
    fn rows(&self) -> [&Reach; 4] {
        [&self.fine, &self.half, &self.quarter, &self.eighth]
    }

    /// Reject invalid direct or persisted settings before scanning a window.
    pub fn valid(&self) -> bool {
        self.rows().iter().all(|r| {
            (0.0..=MAX_REACH).contains(&r.x)
                && (0.0..=MAX_REACH).contains(&r.z)
                && (0.0..=SKY).contains(&r.above)
                && (0.0..=SKY).contains(&r.below)
        })
    }

    pub fn uses_height(&self) -> bool {
        self.rows().iter().any(|r| r.above != SKY || r.below != SKY)
    }

    /// Inclusive half-widths in tiles along X and Z.
    pub fn extent(&self) -> [i128; 2] {
        let rows = self.rows();
        [rows.map(|r| r.x), rows.map(|r| r.z)]
            .map(|distances| (distances.into_iter().fold(0., f64::max) / PITCH) as i128)
    }

    /// Offset in metres in the local X, up, Z frame. Outside all four
    /// reaches no simulation is requested. Contact can still demand more.
    pub fn step(&self, offset: [f64; 3]) -> Option<u32> {
        let level = self.rows().iter().position(|r| r.covers(offset))?;
        Some(if self.adaptive { 1 << level } else { 1 })
    }
}

/// Half-open boxes assign each seam once. Spheres include their surface.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ResolutionShape {
    Box { half: [f64; 3] },
    Sphere { radius: f64 },
}

impl ResolutionShape {
    pub fn half_widths(self) -> [f64; 3] {
        match self {
            Self::Box { half } => half,
            Self::Sphere { radius } => [radius; 3],
        }
    }

    pub fn contains(self, delta: [f64; 3]) -> bool {
        match self {
            Self::Box { half } => (0..3).all(|i| (-half[i]..half[i]).contains(&delta[i])),
            Self::Sphere { radius } => delta[0].hypot(delta[1]).hypot(delta[2]) <= radius,
        }
    }
}

oxel_systems::params! {
    /// A local replacement for the general table. The last matching zone wins.
    /// The game supplies the geometry and can layer its pin and rows just like
    /// the global settings, under a stable name for the site.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct ResolutionZone {
        /// Centre in the same chart as the tile samples.
        pub centre: oxel_systems::Location = oxel_systems::Location::ZERO;
        /// Dimensions in metres.
        pub shape: ResolutionShape = ResolutionShape::Sphere { radius: PITCH };
        /// Reach of each step for samples within this zone.
        pub table: Resolution = Resolution::default(), "table";
        /// Keep this site at full resolution even without a player.
        pub pin: bool = false, "pin";
    }
}

#[cfg(test)]
mod resolution_tests {
    use super::*;
    use oxel_systems::params::{Board, Order, Tuned, Value};

    #[test]
    fn a_site_can_be_tuned_per_field() {
        let mut site = Tuned::new(ResolutionZone::default());
        let mut board = Board::default();
        board.read(&mut site);
        assert!(board.astray().next().is_none());
        let tune = Order::Set("table/fine/above".into(), Value::Number(2.));
        assert!(tune.obey(&mut site).is_empty());
        assert_eq!(site.table.step([0., 2., 0.]), Some(1));
        assert_eq!(site.table.step([0., 3., 0.]), Some(2));
        assert_eq!(site.table.step([0., -3., 0.]), Some(1));
        assert_eq!(site.table.step([0., 0., 10. * PITCH]), None);
    }

    #[test]
    fn boxes_assign_a_shared_boundary_to_one_side() {
        let shape = ResolutionShape::Box { half: [1., 2., 3.] };
        assert!(shape.contains([-1., -2., -3.]));
        for edge in [[1., 0., 0.], [0., 2., 0.], [0., 0., 3.]] {
            assert!(!shape.contains(edge));
        }
        let sphere = ResolutionShape::Sphere { radius: 5. };
        assert!(sphere.contains([3., 4., 0.]));
        assert!(!sphere.contains([3., 4., 1.]));
    }
}
