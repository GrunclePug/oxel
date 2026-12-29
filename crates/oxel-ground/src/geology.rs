//! Where undisturbed ground comes from. A project describes one column of
//! soil, rock, water and snow at any address. The simulation asks for columns
//! when something comes near, keeps what changed, and draws the rest as is.
use crate::{CELL, Location, ground::GroundCell};
use oxel_soil::{GroundKind, Layer};

/// One cell of ground before anything touched it, 14 cm on a side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// Top of the soil, or of the bare rock, in metres.
    pub height: f64,
    /// Thickness of loose gravel, sand, dirt and mud lying on the rock, in
    /// metres before compaction. Where the land is steeper than this soil
    /// can rest, the world starts with firm ground at the same height.
    pub soil: [f64; 4],
    /// How far traffic or time has packed that soil, 0 to 1.
    pub compaction: f64,
    /// Additional 0–15 cm cone index above the remoulded mineral plate baseline
    /// from undisturbed structure, root mat, and embedded stones, Pa. Zero is
    /// remoulded soil; prefer [`Self::set_ground`] or [`Self::blend_ground`]
    /// with a [`GroundKind`].
    pub firmness: f64,
    /// Water in the pores, 0 dry to 1 saturated. Up to 1 it clings to the
    /// grains. At 1 it is ground water, which can move.
    pub moisture: f64,
    /// Level of open and ground water in metres, if there is any. Connected
    /// water should share one level, or it starts to flow when disturbed.
    pub water_level: Option<f64>,
    /// Depth of the snow in metres. What kind it is follows from the next four. Usual
    /// values, by the classes of Fierz and others (2009), are
    ///
    /// | | density | bond | grain in mm | water |
    /// |---|---|---|---|---|
    /// | new powder | 60 to 120 | 0 | 0.3 | 0 |
    /// | wind slab | 250 to 400 | 0.3 to 0.6 | 0.3 | 0 |
    /// | settled | 200 to 300 | 0.4 to 1 | 0.3 to 0.5 | 0 |
    /// | coarse old grains, no bonds | 200 to 350 | 0 | 1 to 3 | 0 |
    /// | wet spring snow | 350 to 500 | 0.3 to 1 | 1 to 2 | 0.02 to 0.06 |
    /// | crust that froze again | 400 to 600 | 1 | 1 to 2 | 0 |
    /// | groomed | 450 to 600 | 0.4 to 1 | 0.3 | 0 |
    pub snow_depth: f64,
    /// kg per cubic metre.
    pub snow_density: f64,
    /// Strength of the bonds between its grains, from 0 for snow that just fell or broke
    /// to 1 for what weeks of rest give.
    pub snow_bond: f64,
    /// Diameter of its grains in millimetres.
    pub snow_grain_mm: f64,
    /// Share of its volume that is liquid water. It melts or freezes with the air.
    pub snow_water: f64,
    /// Paved share of the surface, 0 or 1 away from an edge. The soil under
    /// a road is a firm part of it.
    pub asphalt: f64,
    /// Share of the area under low plants and what they drop: green grass and herbs, dry
    /// grass, moss, and litter of leaves and needles. Whatever digs or buries the ground
    /// takes them away, and nothing grows back.
    pub turf: [f64; 4],
    /// Share under the crowns of trees. The ground shows them only so far away that
    /// nobody draws trees.
    pub crowns: f64,
    /// How far the waves of a sea come up here: 0 on dry land, 1 on the line that the last
    /// high water left, falling off within a metre of beach above it, and up to 2 where waves reach
    /// now. 0 on lakes and rivers.
    pub strand: f64,
    /// Strength of the bedrock, 0 friable to 1 solid.
    pub hardness: f64,
    /// Fractured share of the bedrock. Without any, water finds it as smooth
    /// as the floor of a tank.
    pub joints: f64,
    /// Slope that the ground around this cell surely stays below, as a rise
    /// over a run, if that is known. Without it the engine asks for the four
    /// cells around to find out whether loose cover can rest here, and far
    /// ground costs five times as much.
    pub steepest: f64,
}

impl Default for Column {
    fn default() -> Self {
        Self {
            height: 0.,
            soil: [0.; 4],
            compaction: 0.,
            firmness: 0.,
            moisture: 0.15,
            water_level: None,
            snow_depth: 0.,
            snow_density: 150.,
            snow_bond: 0.,
            snow_grain_mm: 0.3,
            snow_water: 0.,
            asphalt: 0.,
            turf: [0.; 4],
            crowns: 0.,
            strand: 0.,
            hardness: 0.7,
            joints: 0.2,
            steepest: f64::INFINITY,
        }
    }
}

impl Column {
    /// Set structural firmness so this undisturbed column reaches `kind`'s
    /// published 0–15 cm cone index (never softening below the mineral baseline).
    pub fn set_ground(&mut self, kind: GroundKind) {
        self.set_cone_index(kind.cone_index_pa());
    }
    /// Blend structural firmness toward `kind`'s published 0–15 cm cone index by
    /// `weight` in `[0, 1]`.
    pub fn blend_ground(&mut self, kind: GroundKind, weight: f64) {
        let w = weight.clamp(0., 1.);
        if w <= 0. {
            return;
        }
        let target = self.firmness_for(kind.cone_index_pa());
        self.firmness += (target - self.firmness) * w;
    }
    /// Set structural firmness for a specific measured 0–15 cm cone index in Pa.
    pub fn set_cone_index(&mut self, cone_index_pa: f64) {
        self.firmness = self.firmness_for(cone_index_pa);
    }
    fn firmness_for(&self, target_ci_pa: f64) -> f64 {
        if !(target_ci_pa > 0. && target_ci_pa.is_finite()) {
            return 0.;
        }
        let layer = Layer {
            soil: self.soil.map(|d| d.max(0.)),
            moisture: self.moisture.clamp(0., 1.),
            compaction: self.compaction.clamp(0., 1.),
            ..Default::default()
        };
        layer.firmness_for_cone_index(target_ci_pa)
    }
    pub(crate) fn is_finite(&self) -> bool {
        let Self {
            height,
            soil,
            compaction,
            firmness,
            moisture,
            water_level,
            snow_depth,
            snow_density,
            snow_bond,
            snow_grain_mm,
            snow_water,
            asphalt,
            turf,
            crowns,
            strand,
            hardness,
            joints,
            steepest,
        } = self;
        [
            height,
            compaction,
            firmness,
            moisture,
            snow_depth,
            snow_density,
            snow_bond,
            snow_grain_mm,
            snow_water,
            asphalt,
            hardness,
            joints,
            crowns,
            strand,
        ]
        .into_iter()
        .chain(soil)
        .chain(turf)
        .chain(water_level)
        .all(|v| v.is_finite())
            && !steepest.is_nan()
    }
    pub(crate) fn cell(self, air_c: f64) -> GroundCell {
        // What lies under a road is built up and firm.
        let paved = self.asphalt.clamp(0., 1.);
        let mut layer = Layer {
            soil: self.soil.map(|d| d.max(0.) * (1. - paved)),
            moisture: self.moisture.clamp(0., 1.),
            compaction: self.compaction.clamp(0., 1.),
            firmness: self.firmness.max(0.) * (1. - paved),
            ..Default::default()
        };
        layer.bed = self.height - layer.depth();
        let hardness = self.hardness.clamp(0., 1.);
        let mut cell = GroundCell {
            layer,
            asphalt: paved,
            turf: self.turf.map(|t| t.clamp(0., 1.) * (1. - paved)),
            crowns: self.crowns.clamp(0., 1.),
            substrate: [
                hardness + (1. - hardness) * paved,
                self.joints.clamp(0., 1.) * (1. - paved),
            ],
            ..Default::default()
        };
        let snow = self.snow_depth.max(0.);
        cell.env.snow_depth = snow;
        cell.env.snow_swe = snow * self.snow_density.clamp(50., 917.) * 0.001;
        cell.env.snow_bond = self.snow_bond.clamp(0., 1.);
        if snow > 0. {
            cell.env.snow_grain_m = 0.001 * self.snow_grain_mm.clamp(0., 10.);
        }
        cell.env.snow_liquid = snow
            * self
                .snow_water
                .clamp(0., 1. - self.snow_density.clamp(50., 917.) / 917.);
        cell.env.snow_temp_c = if cell.env.snow_liquid > 0. {
            0.
        } else {
            air_c.min(0.)
        };
        cell.env.damp = cell.layer.moisture;
        cell.sync();
        if let Some(level) = self.water_level {
            let depth = cell.layer.depth();
            if depth > 0. {
                let filled = ((level - cell.layer.bed) / depth).clamp(0., 1.);
                if filled > 0. {
                    cell.env.pore_water = cell.env.pore_capacity() * filled;
                    cell.layer.moisture = cell.surface_moisture(&Default::default());
                }
            }
            cell.env.water.depth = (level - cell.env.water.bed).max(0.);
        } else if cell.layer.moisture >= 1. {
            // Full pores are ground water up to the surface.
            cell.env.pore_water = cell.env.pore_capacity();
        }
        cell
    }
}

/// A patch of a catchment that receives the world's precipitation even
/// outside the local storm. This describes a supply, never a water stock.
/// Rising groundwater enters uniformly across the tile, without momentum.
#[derive(Clone, Copy, Debug, Default)]
pub struct Catchment {
    /// Horizontal address in 16 by 16 ground cells.
    pub tile: [i128; 2],
    /// Liquid spring discharge in cubic metres per second, independent of rain.
    pub spring_m3_s: f64,
}

/// A source of undisturbed ground. Any `Fn([f64; 2]) -> Column` taking metres
/// east and south of the origin is one, so a closure is enough to start:
///
/// ```
/// use oxel_ground::{Column, Domain, Location};
/// let mut world = Domain::new_empty(|[x, _z]: [f64; 2]| Column {
///     height: 0.5 * (x * 0.2).sin(),
///     soil: [0., 0.6, 0., 0.],
///     ..Column::default()
/// });
/// world.step_empty(1. / 60., Location::ZERO);
/// assert!(world.sample(Location::new(3., 0., 0.)).height > 0.);
/// ```
///
/// Implement the trait for exact addresses far from the origin, or to change
/// the other answers.
pub trait Geology: Send + Sync {
    /// The ground at a cell of [`CELL`] metres. Always answer the same for
    /// the same address: only columns that changed are stored. Every number
    /// must be finite, or the simulation stops with the address.
    fn column(&self, cell: [i128; 2]) -> Column;
    /// True only when the generated ground, including flooding, is the
    /// same at every address. Edits and weather still belong to the map.
    fn repeats(&self) -> bool {
        false
    }
    /// The ground at a place within a cell, for a box with finer cells than
    /// [`CELL`]. The same everywhere in a cell unless you say more.
    fn place(&self, at: Location) -> Column {
        self.column(at.cell)
    }
    /// Air temperature in °C at the start.
    fn temperature(&self) -> f64 {
        12.
    }
    /// Where a vehicle starts.
    fn spawn(&self) -> Location {
        Location::ZERO
    }
    /// Open-water fetch in metres for fetch-limited wind waves. Lakes span a few
    /// hundred metres; open ocean coasts span tens to hundreds of kilometres.
    fn fetch(&self) -> f64 {
        320.
    }
    /// Whether the water in a 16-cell tile is at rest until something moves
    /// it. Say no where it should flow from the first step.
    fn still_water(&self, _tile: [i128; 2]) -> bool {
        true
    }
    /// Whether water and weather work on such a tile from the first step. They do where
    /// water flows. Say yes as well where pores fill or drain before anybody comes, and
    /// name those tiles in [`Self::awake`].
    fn works(&self, tile: [i128; 2]) -> bool {
        !self.still_water(tile)
    }
    /// Tiles that are there from the start, wherever the vehicle and the camera are, and
    /// how coarse they are, from 0 for cells of [`CELL`] to 3 for eight times as wide.
    fn awake(&self) -> Vec<([i128; 2], usize)> {
        vec![]
    }
    /// Source tiles to run even without an observer. Supply each tile once.
    /// They start at the widest pitch. Resolution, fronts and contact can
    /// request narrower cells. A still lake needs no permanent fine pin.
    fn catchments(&self) -> Vec<Catchment> {
        vec![]
    }
    /// Where the tide comes in while [`Domain::set_weather`](crate::Domain::set_weather)
    /// lets it.
    fn inlet(&self) -> Option<Inlet> {
        None
    }
    /// The ground at a cell as the engine keeps it in air of so many °C, and
    /// [`Column::steepest`]. A map that works out its own layers answers here, and its
    /// [`Self::flood`] adds the water. It calls [`GroundCell::sync`] once layers and snow
    /// are set, and says in `env.damp` how wet the soil is further down. Boxes with
    /// finer cells still ask [`Self::place`].
    fn ground(&self, cell: [i128; 2], air_c: f64) -> (GroundCell, f64) {
        let column = self.column(cell);
        assert!(
            column.is_finite(),
            "the ground at cell {cell:?} is not finite: {column:?}"
        );
        (column.cell(air_c), column.steepest)
    }
    /// The same with its still water and full pores. The engine asks once more where
    /// it took loose soil off a steep face. A column has its water already.
    fn flood(&self, _cell: [i128; 2], ground: GroundCell) -> GroundCell {
        ground
    }
}

/// A straight shore open to a sea that rises and falls. The sea stands at the edge
/// towards +X of some tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inlet {
    /// The tiles by their X, and the first and the last by their Z.
    pub column: i128,
    pub rows: [i128; 2],
    /// Metres: the mean level, and how far the tide leaves it.
    pub level: f64,
    pub swing: f64,
    /// Seconds from flood to flood.
    pub period: f64,
}
impl Inlet {
    pub(crate) fn opens(&self, tile: [i128; 2]) -> bool {
        self.beyond(tile) == 0
    }
    /// How many tiles away a tile is.
    pub(crate) fn beyond(&self, [x, z]: [i128; 2]) -> i128 {
        let [first, last] = self.rows;
        (x - self.column).abs().max(first - z).max(z - last)
    }
    pub(crate) fn level(&self, time_s: f64) -> f64 {
        self.level + self.swing * (std::f64::consts::TAU * time_s / self.period).sin()
    }
}

impl<F: Fn([f64; 2]) -> Column + Send + Sync> Geology for F {
    fn column(&self, cell: [i128; 2]) -> Column {
        self(cell.map(|c| (c as f64 + 0.5) * CELL))
    }
    fn place(&self, at: Location) -> Column {
        self([0, 1].map(|k| at.cell[k] as f64 * CELL + at.local[2 * k]))
    }
}

/// A regular grid of heights with smooth interpolation, for imported maps.
/// Combine it with your own soil and water:
///
/// ```
/// use oxel_ground::{Column, Domain, Heightmap};
/// let map = Heightmap::new(2, 2., vec![0., 1., 1., 3.]);
/// let world = Domain::new_empty(move |at: [f64; 2]| Column {
///     height: map.height(at),
///     soil: [0., 0., 0.4, 0.],
///     ..Column::default()
/// });
/// # let _ = world;
/// ```
#[derive(Clone, Debug)]
pub struct Heightmap {
    width: usize,
    spacing: f64,
    heights: Vec<f32>,
}

impl Heightmap {
    /// Rows of `width` heights, `spacing` metres apart, centred on the origin.
    ///
    /// # Panics
    /// If the rows are incomplete, there are fewer than two of them, or a
    /// height is not a number.
    pub fn new(width: usize, spacing: f64, heights: Vec<f32>) -> Self {
        assert!(
            width >= 2
                && spacing > 0.
                && spacing.is_finite()
                && heights.len() >= 2 * width
                && heights.len().is_multiple_of(width),
            "a height map needs at least two complete rows and columns"
        );
        assert!(
            heights.iter().all(|h| h.is_finite()),
            "a height is not a number"
        );
        Self {
            width,
            spacing,
            heights,
        }
    }
    /// Height at a point in metres. The border continues outside the map.
    pub fn height(&self, at: [f64; 2]) -> f64 {
        let size = [self.width, self.heights.len() / self.width];
        let axis = |a: usize| {
            let p =
                (at[a] / self.spacing + 0.5 * (size[a] - 1) as f64).clamp(0., (size[a] - 1) as f64);
            let i = (p.floor() as usize).min(size[a] - 2);
            (i as isize, p - i as f64)
        };
        let ((i, u), (j, v)) = (axis(0), axis(1));
        let post = |i: isize, j: isize| {
            let x = i.clamp(0, size[0] as isize - 1) as usize;
            let z = j.clamp(0, size[1] as isize - 1) as usize;
            f64::from(self.heights[z * self.width + x])
        };
        // Catmull-Rom keeps slopes continuous from one post to the next.
        let cubic = |p: [f64; 4], t: f64| {
            p[1] + 0.5
                * t
                * (p[2] - p[0]
                    + t * (2. * p[0] - 5. * p[1] + 4. * p[2] - p[3]
                        + t * (3. * (p[1] - p[2]) + p[3] - p[0])))
        };
        let row = |j: isize| {
            cubic(
                [post(i - 1, j), post(i, j), post(i + 1, j), post(i + 2, j)],
                u,
            )
        };
        cubic([row(j - 1), row(j), row(j + 1), row(j + 2)], v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Domain;

    fn dunes() -> Domain {
        Domain::new_empty(|[x, z]: [f64; 2]| Column {
            height: 0.4 * (x * 0.31).sin() + 0.2 * (z * 0.22).cos(),
            soil: [0., 0.8, 0., 0.],
            moisture: 0.05,
            ..Default::default()
        })
    }

    #[test]
    fn a_closure_supplies_height_and_soil_everywhere() {
        let world = dunes();
        for at in [[0.7, 0.], [-31.4, 12.2], [812., -90.]] {
            let p = Location::new(at[0], 0., at[1]);
            let s = world.sample(p);
            let centre = [0, 1].map(|a| (p.cell[a] as f64 + 0.5) * CELL);
            let expected = 0.4 * (centre[0] * 0.31).sin() + 0.2 * (centre[1] * 0.22).cos();
            assert!((s.height - expected).abs() < 0.05, "{at:?}");
            assert!((s.soil[1] - 0.8).abs() < 1e-9);
        }
    }

    #[test]
    #[should_panic(expected = "is not finite")]
    fn ground_that_is_not_a_number_stops_with_its_address() {
        Domain::new_empty(|[x, _]: [f64; 2]| Column {
            height: (x - 1.).sqrt(),
            ..Default::default()
        });
    }

    #[test]
    fn a_load_that_is_not_a_number_leaves_no_trace() {
        let mut world = dunes();
        let broken = |ground: &mut dyn crate::Ground, _: Location, dt: f64| {
            for (load, x) in [(f64::NAN, 0.), (1e4, f64::NAN), (f64::INFINITY, 0.)] {
                ground.apply(crate::Contact {
                    point: [x, 0., 0.],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -100., 0.],
                    normal_load: load,
                    pressure: 1e4,
                    length: 0.2,
                    width: 0.2,
                    dt,
                    ..Default::default()
                });
            }
        };
        world.step_with(1. / 60., Location::ZERO, broken);
        assert!(world.diagnostics().is_finite() && world.imprints().is_empty());
        assert_eq!(world.diagnostics().ground_impulse_ns, [0.; 3]);
    }

    #[test]
    fn a_level_lake_stays_still_without_a_vehicle() {
        let mut world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
            height: -0.1 * x,
            soil: [0.1, 0.3, 0., 0.],
            water_level: Some(-0.4),
            ..Default::default()
        });
        let deep = Location::new(9., 0., 0.);
        let before = world.sample(deep);
        assert!((before.water - 0.5).abs() < 0.03, "{}", before.water);
        assert!(world.sample(Location::new(-3., 0., 0.)).water <= 0.);
        for _ in 0..60 {
            world.step_empty(1. / 60., Location::ZERO);
        }
        assert!((world.sample(deep).water - before.water).abs() < 1e-6);
    }

    #[test]
    fn height_maps_pass_through_their_posts_and_continue_outside() {
        let posts = vec![0., 1., 4., 2., 3., 1., 5., 2., 0.];
        let map = Heightmap::new(3, 2.5, posts.clone());
        for (k, &h) in posts.iter().enumerate() {
            let at = [k % 3, k / 3].map(|i| (i as f64 - 1.) * 2.5);
            assert!((map.height(at) - f64::from(h)).abs() < 1e-6);
        }
        assert_eq!(map.height([-99., -2.5]), 0.);
        assert_eq!(map.height([99., 99.]), 0.);
    }
}
