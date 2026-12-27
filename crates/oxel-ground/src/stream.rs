//! What a [`Domain`] shows, on its way from the thread that steps it to the
//! thread that draws.
use crate::{
    Diagnostics, Domain, ImprintPatch, Imprints, Location, Mesh, MeshPatch, Particle, Tread,
    TreadCell, TruckPose, between,
};
use oxel_sea::{foam::Shown, swell};
use oxel_sky::Lately;
use oxel_systems::clock::{Mark, Picture};
use std::sync::Arc;

/// Which ground of which world to prepare for drawing, as in [`Domain::mesh`].
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub world: &'a Domain,
    pub centre: Location,
    pub radius_m: f64,
    pub detail: u8,
}

/// The ground, prints and pickup sampled between the last two ticks, with
/// particle positions at the newest tick. It is the [`Picture`] of a game that
/// runs a [`Domain`] on the thread of a [`clock`](crate::systems::clock):
///
/// ```no_run
/// use oxel_ground::systems::clock::{Live, Simulation};
/// use oxel_ground::{Controls, Domain, Stream, View};
///
/// struct Drive { world: Domain, controls: Controls }
/// impl Simulation for Drive {
///     type Command = Controls;
///     type State = ();
///     type Picture = Stream;
///     fn command(&mut self, controls: Controls) { self.controls = controls; }
///     fn step(&mut self, dt: f64) -> bool {
///         self.world.step(dt, self.controls);
///         true
///     }
///     fn state(&mut self) {}
///     fn view(&self) -> View<'_> {
///         let centre = self.world.pose().position;
///         View { world: &self.world, centre, radius_m: 1800., detail: 2 }
///     }
/// }
///
/// let world = oxel_divide::open(oxel_divide::Scenario::ProvingGround, 42);
/// let mut live = Live::start(Drive { world, controls: Controls::default() }, || {});
/// loop {
///     live.send(Controls { throttle: 1., ..Controls::default() });
///     let frame = live.frame();
///     // Draw mesh, imprints and particles of frame.picture, the pickup at
///     // its pose, and pass frame.lag_s on in the renderer's settings.
///     let pickup = frame.picture.pose(frame.blend);
///     # let _ = pickup;
/// }
/// ```
pub struct Stream {
    pub mesh: Mesh,
    moving: crate::mesh::MovingPosts,
    marks: crate::imprint::MovingPrints,
    pub imprints: Imprints,
    lugs: [MovingLugs; 4],
    pub treads: [Box<Tread>; 4],
    /// Draw each at `position - pace * lag_s`. It is the list that the tick made.
    pub particles: Arc<Vec<Particle>>,
    /// Foam on the water.
    pub foam: Vec<Shown>,
    /// Waves on their way over it.
    pub swell: swell::Picture,
    pub diagnostics: Diagnostics,
    /// Of the newest tick, and the clock of the one before.
    lately: Lately,
    clock: f64,
    poses: [TruckPose; 2],
    /// Seconds between those.
    apart: f64,
}

enum TreadPatch {
    Whole(Box<Tread>),
    Lugs {
        sectors: Vec<(usize, Vec<TreadCell>)>,
    },
}

/// What one tick changes in a [`Stream`].
#[derive(Default)]
pub struct StreamPatch {
    mesh: MeshPatch,
    imprints: ImprintPatch,
    treads: Vec<TreadPatch>,
    particles: Arc<Vec<Particle>>,
    foam: Vec<Shown>,
    swell: swell::Picture,
    diagnostics: Diagnostics,
    lately: Lately,
    pose: TruckPose,
}

/// What the patches so far contain.
#[derive(Default)]
pub struct Sent {
    imprints: [u64; 2],
    treads: [Option<(usize, Vec<u64>)>; 4],
    world: u64,
}

impl Sent {
    fn tread(&mut self, i: usize, tread: &Tread) -> TreadPatch {
        let key = tread.cells.as_ptr().addr();
        let new = tread.sector_revision.to_vec();
        let block = tread.cells.len() / new.len();
        let patch = match &self.treads[i] {
            Some((old, seen)) if *old == key => TreadPatch::Lugs {
                sectors: (0..new.len())
                    .filter(|&s| seen[s] != new[s])
                    .map(|s| (s, tread.cells[s * block..(s + 1) * block].to_vec()))
                    .collect(),
            },
            _ => TreadPatch::Whole(Box::new(tread.clone())),
        };
        self.treads[i] = Some((key, new));
        patch
    }
}

// Only the lugs that gained or shed material need a pair of samples.
// Upload stamps belong to the sampled wheel, not to the simulation.
#[derive(Default)]
struct MovingLugs {
    cells: Vec<(usize, TreadCell, TreadCell)>,
    sectors: Vec<usize>,
    blend: f32,
}
impl MovingLugs {
    fn refresh(&mut self, mine: &mut Box<Tread>, patch: TreadPatch, pair: bool) {
        self.sample(mine, 1.);
        self.cells.clear();
        self.sectors.clear();
        match patch {
            TreadPatch::Whole(tread) => *mine = tread,
            TreadPatch::Lugs { sectors } => {
                if sectors.is_empty() {
                    return;
                }
                mine.revision += 1;
                for (s, cells) in sectors {
                    mine.sector_revision[s] = mine.revision;
                    let at = s * cells.len();
                    if pair {
                        self.sectors.push(s);
                        for (i, &new) in cells.iter().enumerate() {
                            let old = mine.cells[at + i];
                            if old != new {
                                self.cells.push((at + i, old, new));
                            }
                        }
                    }
                    mine.cells[at..at + cells.len()].copy_from_slice(&cells);
                }
            }
        }
        self.blend = 1.;
    }
    fn sample(&mut self, mine: &mut Tread, t: f32) {
        if self.cells.is_empty() || self.blend == t {
            return;
        }
        self.blend = t;
        mine.revision += 1;
        for &s in &self.sectors {
            mine.sector_revision[s] = mine.revision;
        }
        let w = f64::from(t);
        for &(i, a, b) in &self.cells {
            mine.cells[i] = if t == 1. {
                b
            } else {
                TreadCell {
                    mineral_kg: std::array::from_fn(|j| {
                        a.mineral_kg[j] * (1. - w) + b.mineral_kg[j] * w
                    }),
                    snow_kg: a.snow_kg * (1. - w) + b.snow_kg * w,
                    water_kg: a.water_kg * (1. - w) + b.water_kg * w,
                    snow_density: a.snow_density * (1. - t) + b.snow_density * t,
                    snow_temperature: a.snow_temperature * (1. - t) + b.snow_temperature * t,
                    gravel_d50_m: a.gravel_d50_m * (1. - t) + b.gravel_d50_m * t,
                    moisture: a.moisture * (1. - t) + b.moisture * t,
                    coverage: a.coverage * (1. - t) + b.coverage * t,
                    film_m: a.film_m * (1. - t) + b.film_m * t,
                    depth_m: a.depth_m * (1. - t) + b.depth_m * t,
                    ..b
                }
            };
        }
    }
}

impl Picture for Stream {
    type View<'a> = View<'a>;
    type Patch = StreamPatch;
    type Sent = Sent;
    type Draft = Mesh;

    fn take(sent: &mut Sent, mesh: &mut Mesh, view: View<'_>, patch: &mut StreamPatch) -> Mark {
        let world = view.world;
        world.look(view.centre, view.radius_m, view.detail, mesh);
        let owner = mesh.owner();
        if std::mem::replace(&mut sent.world, owner) != owner {
            sent.treads = Default::default();
        }
        patch.particles = world.flying();
        patch.foam.clear();
        patch.foam.extend(world.foam().shown());
        patch.swell.take(world.swell());
        let prints = world.imprints();
        patch.imprints = prints.patch_since(sent.imprints[0], sent.imprints[1]);
        sent.imprints = [prints.owner(), prints.revision()];
        patch.treads.clear();
        patch
            .treads
            .extend((0..4).map(|i| sent.tread(i, world.tread(i))));
        (patch.pose, patch.diagnostics) = (world.pose(), world.diagnostics());
        patch.lately = world.lately();
        Mark {
            time: patch.diagnostics.time,
            run: [owner, world.placements()],
        }
    }

    fn finish(mesh: &mut Mesh, patch: &mut StreamPatch) {
        mesh.draw();
        mesh.write_patch(&mut patch.mesh);
    }

    fn new(mut first: StreamPatch) -> Self {
        let mut treads = std::mem::take(&mut first.treads).into_iter();
        let treads = std::array::from_fn(|_| match treads.next() {
            Some(TreadPatch::Whole(tread)) => tread,
            _ => unreachable!("the first patch holds all of the four treads"),
        });
        let mut stream = Self {
            mesh: Mesh::default(),
            moving: Default::default(),
            marks: Default::default(),
            imprints: Imprints::default(),
            lugs: Default::default(),
            treads,
            particles: Arc::default(),
            foam: Vec::new(),
            swell: Default::default(),
            diagnostics: Diagnostics::default(),
            lately: Lately::default(),
            clock: 0.,
            poses: [first.pose; 2],
            apart: 0.,
        };
        stream.apply(&mut [first], true);
        stream
    }

    fn apply(&mut self, due: &mut [StreamPatch], jumped: bool) {
        self.moving
            .apply(&mut self.mesh, due.iter().map(|p| &p.mesh), jumped);
        let count = due.len();
        for (i, patch) in due.iter_mut().enumerate() {
            self.marks.apply(
                &mut self.imprints,
                std::mem::take(&mut patch.imprints),
                !jumped && i + 1 == count,
            );
            for ((lugs, mine), tread) in self
                .lugs
                .iter_mut()
                .zip(&mut self.treads)
                .zip(patch.treads.drain(..))
            {
                lugs.refresh(mine, tread, !jumped && i + 1 == count);
            }
            // Whatever nobody shows any more goes back to the world.
            self.particles = std::mem::take(&mut patch.particles);
            std::mem::swap(&mut self.foam, &mut patch.foam);
            std::mem::swap(&mut self.swell, &mut patch.swell);
            self.apart = patch.diagnostics.time - self.diagnostics.time;
            self.diagnostics = patch.diagnostics;
            self.poses = [self.poses[1], patch.pose];
            self.clock =
                std::mem::replace(&mut self.lately, std::mem::take(&mut patch.lately)).clock;
        }
        if jumped {
            self.poses[0] = self.poses[1];
            self.clock = self.lately.clock;
        }
    }
    fn sample(&mut self, blend: f64) {
        self.moving.sample(&mut self.mesh, blend as f32);
        for (lugs, mine) in self.lugs.iter_mut().zip(&mut self.treads) {
            lugs.sample(mine, blend as f32);
        }
        self.marks.sample(&mut self.imprints, blend as f32);
    }
}

impl Stream {
    /// The pickup on its way between the last two ticks, with the `blend` of a
    /// [`Frame`](crate::systems::clock::Frame). Meaningless without one.
    pub fn pose(&self, blend: f64) -> TruckPose {
        between(&self.poses[0], &self.poses[1], self.apart, blend)
    }
    /// What the weather did to the ground of the mesh, with the moment that a frame
    /// shows. The renderer takes it.
    pub fn lately(&self, blend: f64) -> Lately {
        let clock = self.clock + (self.lately.clock - self.clock) * blend;
        Lately {
            clock,
            ..self.lately.clone()
        }
    }
}
