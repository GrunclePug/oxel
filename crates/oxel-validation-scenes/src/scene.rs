//! Rigs to look at. A [`Scene`] is one run of a rig: its small world, a clock
//! of its own that starts at zero, and beside it what was measured. The lab
//! shows every rig that has one, see [`SHOWS`](crate::SHOWS).
use oxel_ground::{CELL, Column, Domain, Geology, Location};
use std::sync::Arc;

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
    /// Optional fixed `[low, high]` bounds for X and Y on the board.
    pub bounds: [[Option<f64>; 2]; 2],
    pub view: View,
    pub bodies: Vec<Body>,
    /// Lines through what was measured, where it lies in this world now.
    pub outlines: Vec<Vec<Location>>,
    pub graph: Graph,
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
        // Sunlit outdoor proving-ground meadow beyond the yard.
        Column {
            height: self.floor,
            soil: [0.05, 0.05, 0.3, 0.],
            turf: [0.68, 0.24, 0.08, 0.],
            compaction: 0.5,
            moisture: 0.2,
            hardness: 0.7,
            joints: 0.2,
            steepest: 0.,
            ..Column::default()
        }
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
            bounds: [[None; 2]; 2],
            view,
            bodies: vec![],
            outlines: vec![],
            graph,
        };
        let act = Box::new(act);
        Self {
            world,
            play: Play { seen, act },
        }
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
