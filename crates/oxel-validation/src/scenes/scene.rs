//! Rigs to look at. A [`Scene`] is one run of a rig: its small world, a clock
//! of its own that starts at zero, and beside it what was measured. The lab
//! shows every rig that has one, see [`SHOWS`](crate::scenes::SHOWS).
use oxel_ground::{CELL, Column, Domain, Geology, Location};
use oxel_plants::floor::{Crowns, Kind, Lay, SIDE, Season, Site, lay, tile_corner, tile_of, turf};
use std::sync::Arc;

/// Mean temperature of the year at the hall, °C.
const WARM: f64 = 8.;

/// How to begin a rig for someone who watches.
#[derive(Clone, Copy)]
pub struct Show {
    /// The rig that measures it.
    pub rig: &'static str,
    /// Two or three words.
    pub title: &'static str,
    pub begin: fn() -> Scene,
    /// How fast it runs at first, 1 being real time. What is over in a second begins slowed.
    pub pace: f64,
}
impl Show {
    pub const fn new(rig: &'static str, title: &'static str, begin: fn() -> Scene) -> Self {
        Self {
            rig,
            title,
            begin,
            pace: 1.,
        }
    }
    pub const fn slowed(mut self, pace: f64) -> Self {
        self.pace = pace;
        self
    }
}

pub struct Scene {
    pub world: Domain,
    pub play: Play,
}
/// What happens in the world of a scene.
pub struct Play {
    pub seen: Seen,
    act: Box<Act>,
}
type Act = dyn FnMut(&mut Domain, &mut Seen, f64) + Send;

/// What there is to see besides the world itself, at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// Seconds since it began, and until there is nothing more to see. Without an end it
    /// goes on until nothing moves any more, and whoever runs it sets one then.
    pub time: f64,
    pub lasts: f64,
    /// What to compare, in a sentence.
    pub what: &'static str,
    /// Published source and any scaling, shown on the board when set.
    pub cite: &'static str,
    /// Legend names for the orange reference line and green simulated line.
    pub legend: [&'static str; 2],
    /// Extra live instrument readings, with their units, beside the curve value.
    pub gauges: Option<[(f64, &'static str); 2]>,
    /// Optional fixed `[low, high]` bounds for X and Y on the board.
    pub bounds: [[Option<f64>; 2]; 2],
    pub view: View,
    /// Surrounding outdoor meadow where real grass tufts grow outside the testing pad.
    pub meadow: Option<Meadow>,
    pub bodies: Vec<Body>,
    /// Live trees use the normal bark, needles and moving branch surfaces.
    pub trees: Option<Trees>,
    /// Lines through what was measured, where it lies in this world now.
    pub outlines: Vec<Vec<Location>>,
    pub graph: Graph,
}

#[derive(Clone)]
pub struct Trees(pub Arc<oxel_plants::woods::Seen>);
impl PartialEq for Trees {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl std::fmt::Debug for Trees {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trees")
            .field("pieces", &self.0.pieces.len())
            .finish()
    }
}

/// Surrounding proving-ground meadow outside an exhibit's paved apron and gravel curb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meadow {
    /// World-space `[low, high]` `[x, z]` rectangle kept clear of tufts (exhibit, pad, curb).
    pub clear: [[f64; 2]; 2],
    /// Elevation of the surrounding meadow, m.
    pub floor: f64,
    /// Cold winter exhibits draw dry winter grass instead of summer turf.
    pub winter: bool,
}
impl Meadow {
    /// Meadow outside a `Stand` whose inner corners are `corners` at elevation `floor`.
    pub fn around(corners: [[f64; 2]; 2], floor: f64) -> Self {
        let apron = 19.5 * CELL;
        Self {
            clear: [
                [corners[0][0] - apron, corners[0][1] - apron],
                [corners[1][0] + apron, corners[1][1] + apron],
            ],
            floor,
            winter: false,
        }
    }
    pub const fn winter(mut self) -> Self {
        self.winter = true;
        self
    }
    /// Distance in metres outside the clear rectangle, or `0.` inside it.
    pub fn edge(&self, [x, z]: [f64; 2]) -> f64 {
        let dx = (self.clear[0][0] - x).max(x - self.clear[1][0]).max(0.);
        let dz = (self.clear[0][1] - z).max(z - self.clear[1][1]).max(0.);
        dx.max(dz)
    }
    /// Site for `oxel_plants::floor::lay` at `at`, returning paved ground inside `clear`.
    pub fn site(&self, at: Location) -> Site {
        let [x, _, z] = at.relative_to(Location::ZERO);
        let edge = self.edge([x, z]);
        if edge <= 0. {
            let paved = Column {
                height: self.floor,
                asphalt: 1.,
                ..Column::default()
            };
            return Site {
                soil: [0.; 4],
                moisture: 0.,
                trodden: 1.,
                ..Site::of(&paved, WARM)
            };
        }
        let col = meadow_column([x, z], self.floor, edge, self.winter);
        Site {
            trodden: meadow_trodden([x, z], edge),
            ..Site::of(&col, WARM)
        }
    }
    /// Pack nearby grass, clover, moss and stone tufts within 72 m of `around` for GPU drawing.
    pub fn lay_tiles(&self, around: Location) -> Vec<([i128; 2], Vec<[u32; 3]>)> {
        let here = tile_of(around);
        let wide = SIDE as f64 * CELL;
        let season = if self.winter {
            Season::Winter
        } else {
            Season::Summer
        };
        let mut out = Vec::new();
        for dz in -8..=8 {
            for dx in -8..=8 {
                let tile = [here[0] + dx, here[1] + dz];
                let corner = tile_corner(tile).translated([0.5 * wide, 0., 0.5 * wide]);
                let [rx, _, rz] = corner.relative_to(around);
                let far = (rx.hypot(rz) - 0.7 * wide).max(0.);
                if far >= 72. {
                    continue;
                }
                let plants = lay(
                    tile,
                    &Lay {
                        seed: 11,
                        site: &|at| self.site(at),
                        stems: &[],
                        season,
                        keep: &|kind| meadow_keep(kind, far),
                    },
                );
                if !plants.is_empty() {
                    out.push((tile, plants.iter().map(|p| p.packed()).collect()));
                }
            }
        }
        out
    }
}

fn meadow_keep(kind: Kind, far: f64) -> f64 {
    use Kind::*;
    let base = match kind {
        _ if kind.blades() && !kind.fern() => 0.72,
        Dandelion => 0.85,
        MossA | MossB => 0.45,
        StoneA | StoneB | StoneC => 0.40,
        _ => return 0.,
    };
    if far >= 72. {
        return 0.;
    }
    base * (34. / far.max(34.)).powi(2) * ((72. - far) / 19.).clamp(0., 1.)
}

/// Smooth hash value noise in `[0, 1]` at scale `size` m, rotated by `angle` so no grid shows.
fn patch([x, z]: [f64; 2], size: f64, salt: u64, angle: f64) -> f64 {
    let (s, c) = angle.sin_cos();
    let [u, v] = [(x * c - z * s) / size, (x * s + z * c) / size];
    let (ix, fx) = (u.floor() as i64, u - u.floor());
    let (iz, fz) = (v.floor() as i64, v - v.floor());
    let sx = fx * fx * (3. - 2. * fx);
    let sz = fz * fz * (3. - 2. * fz);
    let post = |a: i64, b: i64| {
        let mut h = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ salt.wrapping_mul(0xd6e8_feb8_6659_fd93);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h ^ (h >> 31)) as f64 / u64::MAX as f64
    };
    let row = |b| post(ix, b) + (post(ix + 1, b) - post(ix, b)) * sx;
    row(iz) + (row(iz + 1) - row(iz)) * sz
}

fn meadow_trodden(at: [f64; 2], edge_m: f64) -> f64 {
    let curb = (1. - (edge_m / 3.2).clamp(0., 1.)) * 0.45;
    let bare = ((patch(at, 13., 5, 0.9) - 0.68) / 0.32).clamp(0., 1.) * 0.35;
    (curb + bare).clamp(0., 0.85)
}

/// Varied proving-ground meadow column with broad dry/lush/mossy colour patches from `oxel-plants`.
pub fn meadow_column(at: [f64; 2], floor: f64, edge_m: f64, winter: bool) -> Column {
    // Broad landscape patches (24 m and 54 m) keep far horizons from repeating.
    let dry_macro = 0.6 * patch(at, 24., 1, 0.37) + 0.4 * patch(at, 54., 2, 1.13);
    let damp_hollow = patch(at, 34., 3, 0.71);
    let stony = patch(at, 17., 4, 1.48);

    let sand = 0.03 + 0.24 * dry_macro * dry_macro;
    let gravel = 0.02 + 0.14 * stony * stony + 0.08 * (1. - (edge_m / 2.5).clamp(0., 1.));
    let dirt = 0.16 + 0.24 * (1. - dry_macro) + 0.08 * damp_hollow;
    let moisture = (0.10 + 0.34 * (1. - dry_macro) + 0.12 * damp_hollow).clamp(0.08, 0.56);

    let mut col = Column {
        height: floor,
        soil: [gravel, sand, dirt, 0.],
        compaction: 0.5,
        moisture,
        hardness: 0.7,
        joints: 0.2,
        steepest: 0.,
        ..Column::default()
    };
    let site = Site {
        trodden: meadow_trodden(at, edge_m),
        ..Site::of(&col, WARM)
    };
    let season = if winter {
        Season::Winter
    } else {
        Season::Summer
    };
    col.turf = turf(
        Location::new(at[0], floor, at[1]),
        &site,
        &Crowns::default(),
        season,
        0.,
    );
    col
}

/// From where it shows best. The camera goes along when `middle` moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub middle: Location,
    /// Metres from there, and angles in radians: the way the camera looks from
    /// +Z towards +X, and how far down.
    pub range: f64,
    pub yaw: f64,
    pub pitch: f64,
}

/// Something that is not ground: a plate, a ball. The pickup's own wheel shows
/// without one.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub form: Form,
    pub at: Location,
    /// Local to world, [x, y, z, w].
    pub turn: [f64; 4],
}
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    Ball {
        radius: f64,
    },
    /// Half of each edge.
    Block {
        half: [f64; 3],
    },
    /// Upright.
    Rod {
        radius: f64,
        half: f64,
    },
    Skin(Skin),
}

/// Any other form, as triangles. Clones share them, and two are the same only
/// if one is a clone of the other, so a form that changes is a new one.
#[derive(Clone, Debug)]
pub struct Skin(pub Arc<Triangles>);
impl PartialEq for Skin {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Triangles {
    pub corners: Vec<Corner>,
    /// Three for each, against the clock seen from outside.
    pub indices: Vec<u32>,
}
#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    /// Linear.
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
}

/// A curve of the rig beside the measured one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub axes: [&'static str; 2],
    /// Each a line through measured points, or one point alone.
    pub measured: Vec<Vec<[f64; 2]>>,
    pub ours: Vec<[f64; 2]>,
}
impl Graph {
    /// Read the orange polyline at the same abscissa as the simulation.
    /// Bands, vertical marks and separate points have no single reference value.
    pub fn reference_at(&self, x: f64) -> Option<f64> {
        let [line] = self.measured.as_slice() else {
            return None;
        };
        if !line.windows(2).all(|pair| pair[0][0] < pair[1][0]) {
            return None;
        }
        let pair = line.windows(2).find(|p| p[0][0] <= x && x <= p[1][0])?;
        let ([a, left], [b, right]) = (pair[0], pair[1]);
        Some(left + (right - left) * ((x - a) / (b - a)))
    }

    /// Append `point` when the curve is empty, `force` is set, or the x step
    /// since the last stored sample is at least `min_step`. Keeps sample counts
    /// bounded and independent of tick rate.
    pub fn record(&mut self, point: [f64; 2], min_step: f64, force: bool) {
        if force
            || self.ours.is_empty()
            || self
                .ours
                .last()
                .is_some_and(|p| (point[0] - p[0]).abs() >= min_step)
        {
            self.ours.push(point);
        }
    }
}

/// The ground of a small world, standing on the floor of a hall. What lies
/// beyond its walls is only ever seen, so the floor and a rim cost nothing.
pub struct Stand<G> {
    ground: G,
    walls: [[i128; 2]; 2],
    floor: f64,
    rims: [[Option<f64>; 2]; 2],
}
impl<G: Geology> Stand<G> {
    /// For a box between the same `corners`, on a floor at this height.
    pub fn new(ground: G, corners: [[f64; 2]; 2], floor: f64) -> Self {
        let walls = corners.map(|c| c.map(|v| (v / CELL).round() as i128));
        let rims = [[None; 2]; 2];
        Self {
            ground,
            walls,
            floor,
            rims,
        }
    }
    /// Walls up to this height, for a tank. First the two at the low
    /// ends of X and Z, then those at the high ends.
    pub fn rims(self, height: f64, standing: [[bool; 2]; 2]) -> Self {
        let rims = standing.map(|side| side.map(|stands| stands.then_some(height)));
        Self { rims, ..self }
    }
}
impl<G: Geology> Geology for Stand<G> {
    fn column(&self, cell: [i128; 2]) -> Column {
        let [low, high] = self.walls;
        // Cells outside on each axis, negative below the low wall.
        let out = [0, 1].map(|k| (cell[k] - low[k]).min(0) + (cell[k] - high[k] + 1).max(0));
        if out == [0, 0] {
            return self.ground.column(cell);
        }
        // Two cells thick so tank walls stay solid at coarser mesh detail levels.
        let next = out.iter().all(|o| o.abs() <= 2);
        let rim = |k: usize| match out[k] {
            0 => None,
            o => self.rims[usize::from(o > 0)][k],
        };
        if let Some(height) = if next { rim(0).or(rim(1)) } else { None } {
            // Pale bare stone tank walls contrast against both water and the dark testing apron.
            return Column {
                height,
                asphalt: 0.,
                hardness: 1.,
                joints: 0.,
                moisture: 0.,
                ..Column::default()
            };
        }
        let dist = out[0].abs().max(out[1].abs());
        // Beyond the immediate wall/plinth edge the yard is dead flat; steepest=0 speeds far mesh.
        let steepest = if dist > 4 { 0. } else { f64::INFINITY };
        if dist <= 16 {
            // Paved asphalt testing apron (~2.2 m) framing each exhibit.
            return Column {
                height: self.floor,
                asphalt: 1.,
                hardness: 1.,
                joints: 0.,
                moisture: 0.,
                steepest,
                ..Column::default()
            };
        }
        if dist <= 19 {
            // Compacted gravel curb transitioning from the testing pad to the meadow.
            return Column {
                height: self.floor,
                soil: [0.25, 0., 0., 0.],
                compaction: 0.9,
                hardness: 0.9,
                joints: 0.,
                moisture: 0.,
                steepest: 0.,
                ..Column::default()
            };
        }
        // Sunlit outdoor proving-ground meadow beyond the yard, broken into broad ecological patches.
        let at = [(cell[0] as f64 + 0.5) * CELL, (cell[1] as f64 + 0.5) * CELL];
        let edge_m = (dist - 19) as f64 * CELL;
        meadow_column(at, self.floor, edge_m, self.ground.temperature() < 1.)
    }
    fn temperature(&self) -> f64 {
        self.ground.temperature()
    }
    fn still_water(&self, tile: [i128; 2]) -> bool {
        self.ground.still_water(tile)
    }
}

impl Scene {
    /// `act` runs the world on by the seconds it is given and notes what they
    /// did. `seen.time` is the time at the end of them.
    pub fn new(
        world: Domain,
        what: &'static str,
        lasts: f64,
        view: View,
        graph: Graph,
        act: impl FnMut(&mut Domain, &mut Seen, f64) + Send + 'static,
    ) -> Self {
        let seen = Seen {
            time: 0.,
            lasts,
            what,
            cite: "",
            legend: ["measured", "simulated"],
            gauges: None,
            bounds: [[None; 2]; 2],
            view,
            meadow: None,
            bodies: vec![],
            trees: None,
            outlines: vec![],
            graph,
        };
        let act = Box::new(act);
        Self {
            world,
            play: Play { seen, act },
        }
    }
    /// Attach outdoor meadow tufts outside the exhibit's paved apron.
    pub fn meadow(mut self, meadow: Meadow) -> Self {
        self.play.seen.meadow = Some(meadow);
        self
    }
    /// Published source and any scaling factor shown on the board.
    pub fn cite(mut self, cite: &'static str) -> Self {
        self.play.seen.cite = cite;
        self
    }
    /// Legend labels for the orange reference and green simulated curves.
    pub fn legend(mut self, reference: &'static str, simulated: &'static str) -> Self {
        self.play.seen.legend = [reference, simulated];
        self
    }
    /// Optional fixed `[low, high]` bounds for the X axis.
    pub fn x_bounds(mut self, low: Option<f64>, high: Option<f64>) -> Self {
        self.play.seen.bounds[0] = [low, high];
        self
    }
    /// Optional fixed `[low, high]` bounds for the Y axis.
    pub fn y_bounds(mut self, low: Option<f64>, high: Option<f64>) -> Self {
        self.play.seen.bounds[1] = [low, high];
        self
    }
}
impl Play {
    /// Run the world on by `dt` seconds, or by what is left. False once it is
    /// over.
    pub fn step(&mut self, world: &mut Domain, dt: f64) -> bool {
        let left = self.seen.lasts - self.seen.time;
        // Less than a thousandth of a step is rounding.
        let goes_on = left > 1e-3 * dt;
        if goes_on {
            let dt = dt.min(left);
            self.seen.time += dt;
            (self.act)(world, &mut self.seen, dt);
        }
        goes_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_puff_reaches_each_measured_cross_section() {
        for rate in [30., 60., 144.] {
            let Scene {
                mut world,
                mut play,
            } = crate::scenes::cases::puff_in_wind();
            while play.step(&mut world, 1. / rate) {}
            let (x, t) = (play.seen.graph.ours.last().unwrap()[0], play.seen.time);
            assert!((x - 300.).abs() < 1e-6, "stopped at {x} m after {t} s");
            for [station, reference, spread] in
                [[100., 4.2, 1.1], [200., 8.9, 2.4], [300., 13.8, 3.5]]
            {
                assert_eq!(play.seen.graph.reference_at(station), Some(reference));
                let p = play
                    .seen
                    .graph
                    .ours
                    .iter()
                    .find(|p| p[0] == station)
                    .unwrap();
                assert!(
                    (p[1] - reference).abs() < spread,
                    "at {station} m: {}",
                    p[1]
                );
            }
            let cloud = world.particles().first().expect("the measured cloud");
            let [x, _, z] = cloud.position.relative_to(Location::ZERO);
            assert!(x.hypot(z) >= 300. && x.hypot(z) <= 300. + 10. / rate);
        }
    }

    #[test]
    fn the_first_rise_at_the_pole_is_timed_separately_from_the_estimate() {
        let Scene {
            mut world,
            mut play,
        } = crate::scenes::splash::two_splashes();
        while play.seen.time < 1.5 {
            play.step(&mut world, 1. / 60.);
        }
        let [(rise, _), (prediction, _)] = play.seen.gauges.expect("rise and prediction");
        assert!((prediction - play.seen.graph.measured[0][0][0]).abs() < 1e-6);
        let [t, _] = play
            .seen
            .graph
            .ours
            .iter()
            .find(|p| p[1] >= 1.)
            .copied()
            .unwrap();
        assert!((t - rise).abs() < 0.04 && rise < prediction);
    }

    #[test]
    fn the_beach_compares_at_the_four_stations() {
        let Scene {
            mut world,
            mut play,
        } = crate::scenes::beach::surf();
        while play.seen.time < 3. * crate::scenes::beach::period() {
            play.step(&mut world, 1. / 30.);
        }
        // A reading compares entire waves at all four stations. It must
        // stay paired with its profile until another wave is complete.
        let complete = play.seen.graph.ours.clone();
        let gauges = play.seen.gauges;
        let outlines = play.seen.outlines.clone();
        while play.seen.time < 3.75 * crate::scenes::beach::period() {
            play.step(&mut world, 1. / 30.);
        }
        assert_eq!(play.seen.graph.ours, complete);
        assert_eq!(play.seen.gauges, gauges);
        assert_eq!(play.seen.outlines, outlines);
        let [(station, _), (error, _)] = play.seen.gauges.expect("largest gap and where");
        let g = &play.seen.graph;
        let (x, peak) = g.measured[0]
            .iter()
            .map(|&[x, y]| {
                let p = g
                    .ours
                    .iter()
                    .find(|p| (p[0] - x).abs() < 1e-8)
                    .expect("gauge position");
                (x, (p[1] - y).abs() * 1000.)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert!((station - x).abs() < 1e-6 && (peak - error).abs() < 1e-6);
    }

    #[test]
    fn the_landing_opens_the_throttle_after_one_second() {
        let coast = |rate: usize| {
            let Scene {
                mut world,
                mut play,
            } = crate::scenes::shore::landing();
            for _ in 0..rate {
                play.step(&mut world, 1. / rate as f64);
            }
            play.seen.bodies[0].at
        };
        // Grouping two steps into one picture must not change the
        // throttle command on the last step of the idle interval.
        let [x, y, z] = coast(30).relative_to(coast(60));
        assert!(
            x.abs() + y.abs() + z.abs() < 1e-7,
            "boat moved early by {z} m"
        );
    }

    #[test]
    fn brakes_and_webbing_respond_between_pictures() {
        let mut runs = vec![];
        for rate in [30., 60., 144.] {
            let Scene {
                mut world,
                mut play,
            } = crate::scenes::cargo::hard_brakes();
            let mut slip = 0_f64;
            while play.step(&mut world, 1. / rate) && play.seen.bodies.len() > 1 {
                slip = slip.max(play.seen.graph.ours.last().unwrap()[1]);
            }
            runs.push([play.seen.graph.measured[0][1][0], slip]);
        }
        for &[off, slip] in &runs {
            let [time, far] = runs[1];
            assert!(
                (off - time).abs() < 0.012,
                "release changed by a frame: {runs:?}"
            );
            assert!(
                (slip - far).abs() < 0.002,
                "slip changed with the clock: {runs:?}"
            );
        }
    }

    #[test]
    fn the_gust_loads_the_sheet_over_the_whole_step() {
        for rate in [30., 60., 144.] {
            let Scene {
                mut world,
                mut play,
            } = crate::scenes::tarp::scene();
            let dt = 1. / rate;
            play.step(&mut world, dt);
            let [(wind, _), _] = play.seen.gauges.unwrap();
            // The average of a linear ramp occurs at the middle of
            // each force evaluation. A long step is split in two.
            let midpoint = dt - 0.5 * dt.min(1. / 60.);
            let expected = 3. + (46. - 3.) * midpoint / 16.;
            assert!(
                (wind - expected).abs() < 1e-9,
                "sampled the end of the gust: {wind} m/s"
            );
        }
    }

    #[test]
    fn the_landing_compares_both_reactions_over_the_same_interval() {
        let Scene {
            mut world,
            mut play,
        } = crate::scenes::shore::landing();
        let mut probe = crate::scenes::shore::Landing::new();
        let h = crate::scenes::tick();
        let mut loss = 0.;
        for _ in 0..crate::scenes::ticks(0.5) {
            play.step(&mut world, h);
            probe.step(0.);
            loss += (1. - probe.floats() - loss) * (1. - (-h / 0.33).exp());
            if let Some(&[stamp, shown]) = play.seen.graph.measured[0].last()
                && (stamp - play.seen.time).abs() < 1e-9
            {
                assert!(
                    (shown - loss).abs() < 1e-6,
                    "at {stamp} s: {shown} vs {loss}"
                );
            }
        }
    }

    #[test]
    fn the_cargo_limit_ends_when_the_strap_is_removed_at_rest() {
        let Scene {
            mut world,
            mut play,
        } = crate::scenes::cargo::hard_brakes();
        let mut off = None;
        let mut largest = 0_f64;
        while play.step(&mut world, 1. / 60.) {
            let seen = &play.seen;
            if seen.bodies.len() == 1 {
                off.get_or_insert_with(|| {
                    assert!(
                        world.pose().velocity[2].abs() < 0.2,
                        "second trial already in motion"
                    );
                    seen.time
                });
                largest = largest.max(seen.graph.ours.last().unwrap()[1]);
            } else {
                assert!(off.is_none(), "detached webbing came back");
            }
        }
        let time = off.expect("the strap comes off before the second run");
        assert!((play.seen.graph.measured[0][1][0] - time).abs() <= 1. / 60. + 1e-6);
        assert!(largest > 0.2, "even the loose crate moved only {largest} m");
    }

    #[test]
    fn torn_eyelets_show_the_force_that_tore_them() {
        for rate in [30., 60., 144.] {
            let Scene {
                mut world,
                mut play,
            } = crate::scenes::tarp::scene();
            let mut peak = 0_f64;
            let mut torn = 0.;
            while play.step(&mut world, 1. / rate) {
                let seen = &play.seen;
                peak = peak.max(seen.graph.ours.last().unwrap()[1]);
                if let Some([(_, _), (count, _)]) = seen.gauges
                    && count > torn
                {
                    torn = count;
                    assert!(
                        seen.graph.ours.last().unwrap()[1] >= seen.graph.measured[0][0][1],
                        "tear {count} below the limit at {rate} Hz"
                    );
                }
            }
            assert!(torn > 0., "no tear at {rate} Hz, highest reading {peak} N");
            assert!(
                play.seen.time <= crate::scenes::tarp::PASSED + crate::scenes::tarp::LEFT + 1e-7,
                "{rate} Hz, clock ran off the chart at {} s",
                play.seen.time
            );
        }
    }

    #[test]
    fn the_flange_times_the_fall_between_two_known_heights() {
        for rate in [30., 60., 144.] {
            let Scene {
                mut world,
                mut play,
            } = crate::scenes::flange::pipe_flange();
            while play.step(&mut world, 1. / rate) {}
            let [(time, _), (ideal, _)] = play.seen.gauges.expect("flight time and ballistic time");
            assert!(ideal > 70. && ideal < 240. && time < 1.3 * ideal);
            // Sliding friction can delay the landing. The finite difference
            // for entry speed is centred up to half a substep from the mark.
            let uncertainty = 500. / rate.max(120.);
            assert!(
                time + uncertainty >= ideal,
                "flange outran gravity at {rate} Hz: {time} ms, ballistic {ideal} ms"
            );
        }
    }

    #[test]
    fn each_flume_photograph_compares_the_same_moment() {
        let Scene {
            mut world,
            mut play,
        } = crate::scenes::cases::dam_break_flume();
        let mut last = Graph::default();
        let mut photos = 0;
        while play.step(&mut world, 1. / 30.) {
            let seen = &play.seen;
            if seen.graph.measured.is_empty() {
                continue;
            }
            if last.measured == seen.graph.measured {
                assert!(
                    last.ours == seen.graph.ours,
                    "the simulated profile moved between photographs"
                );
            } else {
                photos += 1;
                last = seen.graph.clone();
            }
        }
        assert!(photos >= 3, "only {photos} photographs");
    }

    /// Both posts across the wall and the whole corner carry the same
    /// top. The interactive mesh has a continuous cap, also at each bend.
    #[test]
    fn the_four_tank_corners_join_the_full_thickness_of_both_walls() {
        use oxel_ground::Mesh;
        let corners = [[-4. * CELL; 2], [4. * CELL; 2]];
        let tank =
            Stand::new(|_: [f64; 2]| Column::default(), corners, -0.5).rims(1., [[true; 2]; 2]);
        for x in -7i128..7 {
            for z in -7i128..7 {
                let edge = x.max(-x - 1).max(z.max(-z - 1));
                let y = if edge < 4 {
                    0.
                } else if edge < 6 {
                    1.
                } else {
                    -0.5
                };
                assert_eq!(tank.column([x, z]).height, y);
            }
        }
        let world = Domain::new_box(tank, corners);
        for detail in [0, 2] {
            let mut mesh = Mesh::default();
            world.mesh(Location::ZERO, 8., detail, &mut mesh);
            let mut caps = [false; 4];
            for t in mesh.triangles() {
                if !t.iter().all(|v| (v.position[1] - 1.).abs() < 1e-5) {
                    continue;
                }
                let p = t.map(|v| {
                    mesh.anchor
                        .translated(v.position.map(f64::from))
                        .relative_to(Location::ZERO)
                });
                let [x, z] = [0, 2].map(|i| p.iter().map(|v| v[i]).sum::<f64>() / (3. * CELL));
                if (4.0..6.).contains(&x.abs()) && (4.0..6.).contains(&z.abs()) {
                    caps[2 * usize::from(x > 0.) + usize::from(z > 0.)] = true;
                }
            }
            assert_eq!(caps, [true; 4], "missing a cap at detail {detail}");
        }
    }

    #[test]
    fn the_board_compares_at_the_same_point_and_never_extrapolates() {
        let mut graph = Graph {
            measured: vec![vec![[1., 5.], [2., 3.], [3., 2.]]],
            ..Graph::default()
        };
        assert_eq!(graph.reference_at(1.5), Some(4.));
        assert_eq!(graph.reference_at(3.), Some(2.));
        assert_eq!(graph.reference_at(0.), None);
        assert_eq!(graph.reference_at(4.), None);
        graph.measured.push(vec![[1., 4.], [3., 4.]]);
        assert_eq!(graph.reference_at(2.), None);
        graph.measured = vec![vec![[1., 0.], [1., 4.]]];
        assert_eq!(graph.reference_at(1.), None);
    }

    #[test]
    fn meadow_varies_far_and_keeps_pad_clear_of_tufts() {
        let corners = [[-2., -2.], [2., 2.]];
        let meadow = Meadow::around(corners, 0.);
        // Far meadow must vary in turf mix rather than repeating one constant colour.
        let greens: Vec<f64> = (0..12)
            .map(|i| {
                let p = [10. + f64::from(i) * 9.3, -15. + f64::from(i) * 7.1];
                meadow_column(p, 0., 20., false).turf[0]
            })
            .collect();
        let low = greens.iter().copied().fold(f64::INFINITY, f64::min);
        let high = greens.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(
            high - low > 0.12,
            "far meadow turf must vary noticeably, got range {low:.3}..{high:.3}"
        );
        // Inside the clear apron, site is paved and lays no plants.
        assert_eq!(meadow.site(Location::ZERO).paved, 1.);
        let tiles = meadow.lay_tiles(Location::ZERO);
        assert!(!tiles.is_empty(), "expected nearby meadow tuft tiles");
        let total: usize = tiles.iter().map(|(_, p)| p.len()).sum();
        assert!(total > 100, "expected real nearby tufts, got {total}");
        // Beyond the old ring even the furthest corner of a tile was
        // bare. Count blades, not stones or leaves lying on the turf.
        let distant = tiles
            .iter()
            .filter(|(tile, _)| {
                let half = 0.5 * SIDE as f64 * CELL;
                let [x, _, z] = tile_corner(*tile)
                    .translated([half, 0., half])
                    .relative_to(Location::ZERO);
                (54. ..70.).contains(&x.hypot(z))
            })
            .flat_map(|(_, plants)| plants)
            .filter(|p| Kind::ALL[(p[1] & 255) as usize].blades())
            .count();
        assert!(distant > 300, "only {distant} distant blades in the hall");
    }
}
