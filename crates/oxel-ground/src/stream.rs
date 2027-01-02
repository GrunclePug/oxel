//! What a [`Domain`] shows, on its way from the thread that steps it to the
//! thread that draws.
use crate::{
    Diagnostics, Domain, ImprintPatch, Imprints, Location, Mesh, MeshPatch, Particle, TruckPose,
    between,
};
use oxel_hydro::sea::{foam::Shown, swell, wind_sea::WindSea};
use oxel_sky::{Lately, wind::Flow};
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
/// let world = oxel_ground::divide::open(oxel_ground::divide::Scenario::ProvingGround, 42);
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
    /// Draw each at `position - pace * lag_s`. It is the list that the tick made.
    pub particles: Arc<Vec<Particle>>,
    /// Foam on the water.
    pub foam: Vec<Shown>,
    /// Waves on their way over it.
    pub swell: swell::Picture,
    /// Fetch-limited wind waves and their lee map.
    pub wind_sea: WindSea,
    /// Drifting wind field for shared gust patches.
    pub wind_flow: Flow,
    pub diagnostics: Diagnostics,
    /// Of the newest tick, and the clock of the one before.
    lately: Lately,
    clock: f64,
    poses: [TruckPose; 2],
    /// Seconds between those.
    apart: f64,
}

/// What one tick changes in a [`Stream`].
#[derive(Default)]
pub struct StreamPatch {
    mesh: MeshPatch,
    imprints: ImprintPatch,
    particles: Arc<Vec<Particle>>,
    foam: Vec<Shown>,
    swell: swell::Picture,
    wind_sea: WindSea,
    wind_flow: Flow,
    diagnostics: Diagnostics,
    lately: Lately,
    pose: TruckPose,
}

/// What the patches so far contain.
#[derive(Default)]
pub struct Sent {
    imprints: [u64; 2],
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
        patch.particles = world.flying();
        patch.foam.clear();
        patch.foam.extend(world.foam().shown());
        patch.swell.take(world.swell());
        patch.wind_sea = world.wind_sea().clone();
        patch.wind_flow = world.wind_flow();
        let prints = world.imprints();
        patch.imprints = prints.patch_since(sent.imprints[0], sent.imprints[1]);
        sent.imprints = [prints.owner(), prints.revision()];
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

    fn new(first: StreamPatch) -> Self {
        let mut stream = Self {
            mesh: Mesh::default(),
            moving: Default::default(),
            marks: Default::default(),
            imprints: Imprints::default(),
            particles: Arc::default(),
            foam: Vec::new(),
            swell: Default::default(),
            wind_sea: WindSea::default(),
            wind_flow: Flow::default(),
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
            // Whatever nobody shows any more goes back to the world.
            self.particles = std::mem::take(&mut patch.particles);
            std::mem::swap(&mut self.foam, &mut patch.foam);
            std::mem::swap(&mut self.swell, &mut patch.swell);
            self.wind_sea = std::mem::take(&mut patch.wind_sea);
            self.wind_flow = patch.wind_flow;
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
