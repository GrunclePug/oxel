use crate::cloth::air::{Air, Blow};
use crate::cloth::near::Near;
use crate::cloth::params::{Physics, Solver, TearParams, WetParams};
use crate::cloth::touch::{Form, NONE, Solid, Touch, solve_with_rounds};
use crate::cloth::weave::{Tie, Weave, scale, without};
use crate::cloth::wet::Wet;
use crate::cloth::wide::{Job, N, Trio, Way, Wide, with};
use glam::{DQuat, DVec3, Quat, Vec3A};
use oxel_systems::STANDARD_GRAVITY;

/// A cloth on its way: places in f64, all that changes within a tick in f32.
#[derive(Clone, Debug)]
pub struct Cloth {
    pub weave: Weave,
    pub x: Vec<DVec3>,
    pub near: Near,
    pub air: Air,
    /// Tunable physical parameters (aerodynamics, tearing, mesh bulge).
    pub physics: Physics,
    /// Tunable solver parameters (substepping, contacts, settling, sleeping).
    pub solver: Solver,
    /// Tunable wet-cloth absorption, evaporation, buoyancy and drag parameters.
    pub wet_params: WetParams,
    /// Tunable fabric tearing thresholds, notch stress concentration and fringe geometry.
    pub tear_params: TearParams,
    /// Per-vertex wetness saturation, submersion and water flow state.
    pub wet: Wet,
    /// Points that something else leads, and where they go in this tick.
    pub held: Vec<(usize, Vec3A)>,
    /// Points that are tied to a body.
    pub pins: Vec<Pin>,
    /// From the middle of the cloth to each point when the tick began, and now.
    start: Trio,
    pub place: Trio,
    /// And when the step began.
    from: Trio,
    mid: DVec3,
    /// How far contacts moved each point in the last step.
    pushed: Trio,
    /// Loads on points and triangles from each body, to go on with.
    rests: Vec<Rest>,
    /// Triangles of three points, and all their sides.
    pub(crate) sides: Vec<[u32; 3]>,
    edges: Vec<[u32; 2]>,
    touches: Vec<Touch>,
    /// What of the cloth leans on a body, or is about to.
    leans: Vec<Lean>,
    /// Per-vertex original inverse mass saved while a fixed pin locks the vertex.
    fixed_locked: Vec<bool>,
    fixed_light: Vec<f32>,
    /// Reusable per-step scratch buffers to keep steady-state ticks allocation-free.
    ends: Vec<(Vec3A, Quat)>,
    count: Vec<f32>,
    ties: Vec<Tie>,
    lean: Vec<usize>,
    poses: Vec<(Vec3A, Quat)>,
    gives: Vec<f32>,
    quickest: Vec<f32>,
    far: Vec<f32>,
    pt_seen: Vec<(u32, f32, Vec3A)>,
    corner_close: Vec<bool>,
    old_rests: Vec<Rest>,
    contact_mask: Vec<f32>,
    contact_vel: Trio,
    rain_normals: Vec<Vec3A>,
    pending_tears: Vec<(usize, usize, usize)>,
    first: bool,
    odd: bool,
    /// Into how many its steps are split for a load that comes quickly, and how long
    /// the last one was, s.
    split: usize,
    step: f32,
    /// For how long fewer would do, s, adaptive hold backoff, and time since last drop.
    calm: f32,
    split_hold: f32,
    since_drop: f32,
    /// Seconds of the last tick.
    pub last: f32,
    /// Incremented whenever vertex positions change (not while sleeping).
    revision: u64,
    /// Incremented whenever links or cells tear, signalling [`Net::sync`](crate::cloth::Net::sync).
    pub(crate) topology_revision: u64,
    /// Whether vertex wetness changed since `Weave::apply_wet` last ran.
    wet_dirty: bool,
    /// Ambient air specific humidity (kg/kg), temperature (K) and solar irradiance (W/m²).
    pub(crate) env_humidity: f32,
    pub(crate) env_temp_k: f32,
    pub(crate) env_sun_wm2: f32,
    rest: Rests,
}
/// What holds a point of a cloth to a body: a hook in an eyelet, or a cord from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub point: usize,
    /// Which of the bodies, and where on it, in its own axes from its middle.
    pub solid: usize,
    pub arm: Vec3A,
    /// How far the point may go from there, m.
    pub cord: f32,
    /// N/m. Eyelets give way by a millimetre under 20 kg.
    pub firm: f32,
    /// N at which the cloth tears there or the cord does.
    pub strength: f32,
    /// N with which it pulls at the cloth, on the mean of the last hundredths of a
    /// second.
    pub load: Vec3A,
    /// It holds no longer. [`Clothes::hang`](crate::cloth::Clothes::hang) leaves its cord there.
    pub torn: bool,
    /// What of the cloth is on the end of the cord since then.
    pub scrap: Option<Scrap>,
    /// Locked kinematically to the exact substep arc of `solid` (zero lag).
    pub fixed: bool,
    /// Optional secondary solid `(solid_b, arm_b, weight_b)` for dual-bone blended fixed
    /// anchors (e.g. a garment waist ring or collar spanning two joints).
    pub blend: Option<(usize, Vec3A, f32)>,
}
/// Cloth around an eyelet that tore out, at the moment when it did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrap {
    /// kg.
    pub mass: f32,
    /// From where the cord is tied, m, and how it went, m/s.
    pub at: Vec3A,
    pub speed: Vec3A,
}
impl Pin {
    pub fn new(point: usize, solid: usize, arm: Vec3A) -> Self {
        Self {
            point,
            solid,
            arm,
            cord: 0.,
            strength: f32::INFINITY,
            load: Vec3A::ZERO,
            torn: false,
            scrap: None,
            firm: Physics::default().eyelet_firm,
            fixed: false,
            blend: None,
        }
    }
    /// Locks a point rigidly to a solid, tracking its exact substep arc with zero lag.
    pub fn fixed(point: usize, solid: usize, arm: Vec3A) -> Self {
        Self {
            fixed: true,
            ..Self::new(point, solid, arm)
        }
    }
    /// Locks a point kinematically to the weighted midpoint of two solids (`(1 - weight_b)`
    /// on `solid_a`, `weight_b` on `solid_b`), skipping contact with both parent solids.
    pub fn fixed_blended(
        point: usize,
        solid_a: usize,
        arm_a: Vec3A,
        solid_b: usize,
        arm_b: Vec3A,
        weight_b: f32,
    ) -> Self {
        Self {
            fixed: true,
            blend: Some((solid_b, arm_b, weight_b.clamp(0., 1.))),
            ..Self::new(point, solid_a, arm_a)
        }
    }
    /// On a cord of so many metres instead of a hook.
    pub fn cord(self, cord: f32) -> Self {
        Self { cord, ..self }
    }
    /// Tears at so many newtons.
    pub fn tears(self, strength: f32) -> Self {
        Self { strength, ..self }
    }
}
/// How firmly one of `count` places on a body can be held in a step, N/m: what is
/// light gives way within it.
fn firm(most: f32, s: &Solid, arm: Vec3A, h: f32, count: f32) -> f32 {
    1. / (1. / most.min(s.firm / count) + s.gives(arm) * h * h * count)
}
/// Instead of a number in a list, for a point that a hook or a cord holds.
const TIED: usize = NONE - 1;

/// How long nothing has moved, and what it was like when it fell asleep.
#[derive(Clone, Debug, Default)]
struct Rests {
    /// Where the points were at the last look, and how long ago that was, s.
    mark: Vec<DVec3>,
    since: f32,
    /// How many looks in a row found them there.
    looks: usize,
    asleep: bool,
    /// Where bodies were then, and what the cloth gave them since the last look:
    /// N s and N m s, in their own axes.
    poses: Vec<(DVec3, DQuat)>,
    gave: Vec<(Vec3A, Vec3A)>,
    wind: Vec3A,
    /// Gravity vector under which the cloth fell asleep, m/s².
    gravity: Vec3A,
}

/// What of the cloth is near a body.
#[derive(Clone, Copy, Debug)]
struct Rest {
    body: u32,
    part: Part,
    at: [u32; 3],
    /// Shares of these points when it last touched.
    by: Vec3A,
    normal: Vec3A,
    load: f32,
    rub: Vec3A,
    /// N that threads and body hold against each other here, beyond that.
    firm: f32,
    beside: Option<Beside>,
}
/// Where something of a cloth and a body were nearest when the last step began.
#[derive(Clone, Copy, Debug)]
struct Beside {
    gap: f32,
    /// Away from the body, and the shares of the points.
    out: Vec3A,
    by: Vec3A,
    /// How far it would have gone since the tick began if it had kept to the body.
    was: Vec3A,
}

impl Rest {
    fn new(body: usize, part: Part, at: [u32; 3]) -> Self {
        Self {
            body: body as u32,
            part,
            at,
            by: Vec3A::ZERO,
            normal: Vec3A::ZERO,
            load: 0.,
            rub: Vec3A::ZERO,
            firm: 0.,
            beside: None,
        }
    }
}
/// A point of the cloth at the side of a body.
#[derive(Clone, Copy, Debug)]
struct Lean {
    /// Which of the rests, and the body.
    from: u32,
    body: usize,
    normal: Vec3A,
    /// How far it is from the body, and what beside it bridges the body.
    gap: f32,
    over: f32,
    /// Where it would be if it only went along with the body, from where it was when
    /// the tick began, and the way to it from the middle of the body.
    was: Vec3A,
    arm: Vec3A,
    /// N with which the body held it in the last step.
    held: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Point,
    Edge,
    /// A triangle over a corner of the body.
    Corner(u32),
}

struct Predict<'a>(&'a mut Weave, &'a Trio, f32, Vec3A);

impl Job for Predict<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(w, pushed, h, g) = self;
        let fall = Way(W::all(g.x * h), W::all(g.y * h), W::all(g.z * h));
        w.gather::<W>(h);
        let (h, zero, one) = (W::all(h), W::all(0.), W::all(1.));
        for at in (0..w.len()).step_by(N) {
            let go = Way::<W>::read(&w.go, at);
            // What is not there does not fall.
            let there = zero.below(W::read(&w.light, at), one, zero);
            let speed = Way::read(&w.speed, at) + fall * there;
            go.write(&mut w.gone, at);
            let pushed = Way::read(&w.pushed, at) + Way::read(pushed, at);
            (go + speed * h + pushed).write(&mut w.go, at);
        }
    }
}
/// The first two together.
struct Add<'a>(&'a Trio, &'a Trio, &'a mut Trio);
impl Job for Add<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        for at in (0..self.2.len()).step_by(N) {
            (Way::<W>::read(self.0, at) + Way::read(self.1, at)).write(self.2, at);
        }
    }
}
struct Without<'a>(&'a Trio, &'a mut Trio);
impl Job for Without<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        without::<W>(self.0, self.1);
    }
}
struct Relax<'a>(&'a mut Weave, f32, bool);
impl Job for Relax<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        self.0.relax::<W>(self.1, self.2);
    }
}
/// Per-vertex velocity update with contact-only settling relative to the contacted solid.
/// `mask` holds `1.` for vertices in solid/self contact and a smaller settling weight
/// (with a tighter speed cap `settling`) during genuine sleep settling.
struct Settle<'a>(&'a mut Weave, &'a [f32], &'a Trio, f32, f32, f32, bool);
impl Job for Settle<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(w, mask, body_vel, h, calm_speed, calm_time, settling) = self;
        let (zero, one, over) = (W::all(0.), W::all(1.), W::all(1. / h));
        let calm = W::all(h / calm_time.max(1e-6));
        let slow_speed = calm_speed.max(1e-6);
        let slow = W::all(1. / (slow_speed * slow_speed));
        // During genuine sleep settling (`looks > 0`), gently damp only sub-threshold
        // micro-tremble (< 0.1 * calm_speed) so we never apply upward air-syrup drag
        // to slowly settling hanging hems during the sleep weight-averaging window.
        let micro_speed = (0.1 * slow_speed).max(1e-6);
        let micro = W::all(1. / (micro_speed * micro_speed));
        let settle_mask = W::all(if settling { 1. } else { 0. });
        for at in (0..w.len()).step_by(N) {
            let moved = Way::<W>::read(&w.go, at) - Way::read(&w.gone, at);
            let speed = moved * over;
            let bv = Way::<W>::read(body_vel, at);
            // On fast-moving bodies, damp relative to the body velocity; on nearly-still bodies
            // (e.g. a chest slowly settling in a sheet), blend target toward world rest.
            let carry = (bv.dot(bv) * slow).min(one);
            let target = bv * carry;
            let rel = speed - target;
            let m = W::read(mask, at);
            let contact_damp = calm * m * (one - rel.dot(rel) * slow).max(zero);
            let sleep_damp =
                calm * settle_mask * (one - m) * (one - speed.dot(speed) * micro).max(zero);
            let damp = contact_damp + sleep_damp;
            let base = target * m;
            (base + (speed - base) * (one / (one + damp))).write(&mut w.speed, at);
        }
    }
}
struct End<'a>(&'a mut Weave, f32);
impl Job for End<'_> {
    type Out = f32;
    #[inline(always)]
    fn run<W: Wide>(self) -> f32 {
        self.0.end::<W>(self.1)
    }
}
struct Turn<'a>(&'a mut Weave);
impl Job for Turn<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        self.0.turn_normals::<W>();
    }
}

impl Cloth {
    pub fn new(weave: Weave, at: impl Fn(glam::DVec2) -> DVec3) -> Self {
        let physics = Physics::default();
        let solver = Solver::default();
        let x: Vec<DVec3> = (0..weave.len())
            .map(|k| weave.flat(k).map_or(DVec3::ZERO, &at))
            .collect();
        let thick = weave.fabric.thick as f32;
        let near = Near::new(
            &weave.sheet,
            weave.wide,
            weave.rows,
            thick,
            weave.fabric.grip[0] as f32,
        );
        let n = weave.go.len();
        let x_len = x.len();
        let mut air = Air::new(&weave.sheet, weave.wide, weave.rows, &weave.area);
        air.density = physics.air_density;
        let nu = weave.sheet.size[0];
        let sides = weave.sheet.triangles();
        let sides: Vec<_> = sides
            .iter()
            .map(|t| t.map(|k| weave.at(k % nu, k / nu) as u32))
            .collect();
        let mut edges: Vec<_> = sides
            .iter()
            .flat_map(|t| (0..3).map(|i| [t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3])]))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        Self {
            sides,
            edges,
            weave,
            x,
            near,
            air,
            physics,
            solver,
            wet_params: WetParams::default(),
            tear_params: TearParams::default(),
            wet: Wet::new(x_len),
            start: Trio::new(n),
            place: Trio::new(n),
            from: Trio::new(n),
            mid: DVec3::ZERO,
            pushed: Trio::new(n),
            rests: vec![],
            touches: vec![],
            leans: vec![],
            fixed_locked: vec![false; x_len],
            fixed_light: vec![0.; x_len],
            ends: vec![],
            count: vec![],
            ties: vec![],
            lean: vec![NONE; x_len],
            poses: vec![],
            gives: vec![],
            quickest: vec![0.; x_len],
            far: vec![0.; x_len],
            pt_seen: vec![(u32::MAX, 0., Vec3A::ZERO); x_len],
            corner_close: vec![false; x_len],
            old_rests: vec![],
            contact_mask: vec![0.; n],
            contact_vel: Trio::new(n),
            rain_normals: Vec::with_capacity(x_len),
            pending_tears: vec![],
            held: vec![],
            pins: vec![],
            first: true,
            last: 0.,
            revision: 0,
            topology_revision: 0,
            wet_dirty: false,
            env_humidity: WetParams::default().ambient_humidity,
            env_temp_k: WetParams::default().ambient_temp_k,
            env_sun_wm2: 0.,
            rest: Rests::default(),
            odd: false,
            split: 1,
            step: 0.,
            calm: 0.,
            split_hold: 0.,
            since_drop: f32::INFINITY,
        }
    }
    /// Monotonic counter incremented whenever vertex positions change (unchanged while asleep).
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Monotonic counter incremented whenever fabric links or cells tear.
    pub fn topology_revision(&self) -> u64 {
        self.topology_revision
    }
    /// Total number of torn fabric links.
    pub fn torn_link_count(&self) -> usize {
        self.weave.torn_link_count()
    }
    /// Intact cloth triangles as indices into `Cloth::x`.
    pub fn intact_triangles(&self) -> &[[u32; 3]] {
        &self.sides
    }
    /// Severs the intact link from `(i, j)` along `axis` (`0` = warp `+i`, `1` = weft `+j`),
    /// updating weave, air, self-collision, body contacts and `topology_revision`.
    pub fn tear_link(&mut self, i: usize, j: usize, axis: usize) -> bool {
        let notch = self.tear_params.notch_factor;
        if !self.weave.tear_link(i, j, axis, notch) {
            return false;
        }
        self.sync_after_link_tear(i, j, axis);
        true
    }
    /// Tears every intact link whose midpoint lies within `radius` (m) of `world_point`.
    /// Returns the number of links broken.
    pub fn tear_at(&mut self, world_point: DVec3, radius: f64) -> usize {
        if !(radius > 0. && radius.is_finite()) {
            return 0;
        }
        let r2 = radius * radius;
        let [nu, nv] = self.weave.sheet.size;
        let [cu, cv] = self.weave.sheet.cell_count();
        let mut hits = vec![];
        for j in 0..nv {
            for i in 0..cu {
                let ni = (i + 1) % nu;
                let (a, b) = (self.weave.at(i, j), self.weave.at(ni, j));
                if self.weave.area[a] > 0.
                    && self.weave.area[b] > 0.
                    && (0.5 * (self.x[a] + self.x[b])).distance_squared(world_point) <= r2
                {
                    hits.push((i, j, 0));
                }
            }
        }
        for j in 0..cv {
            for i in 0..nu {
                let nj = (j + 1) % nv;
                let (a, b) = (self.weave.at(i, j), self.weave.at(i, nj));
                if self.weave.area[a] > 0.
                    && self.weave.area[b] > 0.
                    && (0.5 * (self.x[a] + self.x[b])).distance_squared(world_point) <= r2
                {
                    hits.push((i, j, 1));
                }
            }
        }
        let mut count = 0;
        for (i, j, axis) in hits {
            if self.tear_link(i, j, axis) {
                count += 1;
            }
        }
        count
    }
    /// Cuts every intact link whose midpoint comes within half a cell of the 3D line
    /// segment `[from, to]`, creating a clean slit across the fabric. Returns links broken.
    pub fn cut_segment(&mut self, from: DVec3, to: DVec3) -> usize {
        let ab = to - from;
        let ab_len2 = ab.length_squared();
        let reach = 0.5 * f64::from(self.near.cell) + 1e-3;
        let reach2 = reach * reach;
        let dist2 = |p: DVec3| {
            let t = if ab_len2 > 1e-12 {
                ((p - from).dot(ab) / ab_len2).clamp(0., 1.)
            } else {
                0.
            };
            p.distance_squared(from + ab * t)
        };
        let [nu, nv] = self.weave.sheet.size;
        let [cu, cv] = self.weave.sheet.cell_count();
        let mut hits = vec![];
        for j in 0..nv {
            for i in 0..cu {
                let ni = (i + 1) % nu;
                let (a, b) = (self.weave.at(i, j), self.weave.at(ni, j));
                if self.weave.area[a] > 0.
                    && self.weave.area[b] > 0.
                    && dist2(0.5 * (self.x[a] + self.x[b])) <= reach2
                {
                    hits.push((i, j, 0));
                }
            }
        }
        for j in 0..cv {
            for i in 0..nu {
                let nj = (j + 1) % nv;
                let (a, b) = (self.weave.at(i, j), self.weave.at(i, nj));
                if self.weave.area[a] > 0.
                    && self.weave.area[b] > 0.
                    && dist2(0.5 * (self.x[a] + self.x[b])) <= reach2
                {
                    hits.push((i, j, 1));
                }
            }
        }
        let mut count = 0;
        for (i, j, axis) in hits {
            if self.tear_link(i, j, axis) {
                count += 1;
            }
        }
        count
    }
    /// Synchronizes `Air`, `Near`, `sides`, `edges`, and body contact caches after a link
    /// `(i, j, axis)` has already been broken in `self.weave`.
    fn sync_after_link_tear(&mut self, i: usize, j: usize, axis: usize) {
        self.sync_after_link_tears(&[(i, j, axis)]);
    }
    /// Batch-synchronizes `Air`, `Near`, `sides`, `edges`, and body contact caches after
    /// one or more links have already been broken in `self.weave`.
    fn sync_after_link_tears(&mut self, torn: &[(usize, usize, usize)]) {
        if torn.is_empty() {
            return;
        }
        let [nu, nv] = self.weave.sheet.size;
        for &(i, j, axis) in torn {
            self.air.tear_link(i, j, axis);
            self.near.tear_link(i, j, axis, nu, nv);
        }
        self.rebuild_topology_lists();
        self.rests.retain(|r| r.part == Part::Point);
        self.pushed.fill(0.);
        self.wake();
        self.topology_revision = self.topology_revision.wrapping_add(1);
        self.revision = self.revision.wrapping_add(1);
    }
    /// Rebuilds intact triangle list `sides` and intact link list `edges` after tearing.
    fn rebuild_topology_lists(&mut self) {
        let [nu, nv] = self.weave.sheet.size;
        let [cu, cv] = self.weave.sheet.cell_count();
        self.sides.clear();
        for cj in 0..cv {
            for ci in 0..cu {
                if self.weave.cell_tear_mask(ci, cj) != 0 {
                    continue;
                }
                let (_, halves) = self.weave.sheet.halves(ci, cj);
                for half in halves.into_iter().flatten() {
                    self.sides
                        .push(half.map(|k| self.weave.at(k % nu, k / nu) as u32));
                }
            }
        }
        self.edges.clear();
        for t in &self.sides {
            for e in 0..3 {
                let (a, b) = (t[e], t[(e + 1) % 3]);
                self.edges.push([a.min(b), a.max(b)]);
            }
        }
        // Keep intact 1D fringe links so edges on torn borders still collide cleanly with solids.
        for j in 0..nv {
            for i in 0..cu {
                if !self.weave.link_torn(i, j, 0)
                    && self.weave.warp.stiff[i * self.weave.warp.wide + j] > 0.
                {
                    let (a, b) = (
                        self.weave.at(i, j) as u32,
                        self.weave.at((i + 1) % nu, j) as u32,
                    );
                    self.edges.push([a.min(b), a.max(b)]);
                }
            }
        }
        for j in 0..cv {
            for i in 0..nu {
                if !self.weave.link_torn(i, j, 1)
                    && self.weave.weft.stiff[j * self.weave.weft.wide + i] > 0.
                {
                    let (a, b) = (
                        self.weave.at(i, j) as u32,
                        self.weave.at(i, (j + 1) % nv) as u32,
                    );
                    self.edges.push([a.min(b), a.max(b)]);
                }
            }
        }
        self.edges.sort_unstable();
        self.edges.dedup();
    }
    pub fn wetness(&self) -> &[f32] {
        &self.wet.level
    }
    /// Sets wetness saturation `[0, 1]` of vertex `k`, updating mass and waking the cloth.
    pub fn set_wet(&mut self, k: usize, w: f32) {
        self.wet.set(k, w);
        self.wet_dirty = true;
        if self.rest.asleep {
            self.wake();
        }
        self.revision = self.revision.wrapping_add(1);
    }
    /// Sets every vertex's wetness saturation to `w` (`[0, 1]`), updating mass and waking the cloth.
    pub fn soak(&mut self, w: f32) {
        self.wet.soak(w);
        self.wet_dirty = true;
        if self.rest.asleep {
            self.wake();
        }
        self.revision = self.revision.wrapping_add(1);
    }
    /// Absorbs rainfall (`rate_mm_s`, mm/s) on upward-facing cloth vertices over `dt` (s).
    pub fn rain(&mut self, rate_mm_s: f32, dt: f32) {
        if self.first {
            // Populate geometry normals before tick 1 without consuming initial rest-bend setup.
            self.weave.begin(&self.x, false);
        }
        self.rain_normals.clear();
        for k in 0..self.x.len() {
            self.rain_normals.push(self.weave.normal.get(k));
        }
        let was_active = self.wet.is_active();
        self.wet.rain(
            &self.weave.area,
            &self.rain_normals,
            rate_mm_s,
            dt,
            &self.weave.fabric,
        );
        if self.wet.is_active() || was_active {
            self.wet_dirty = true;
            if self.rest.asleep {
                self.wake();
            }
            self.revision = self.revision.wrapping_add(1);
        }
    }
    /// Records submersion fraction `[0, 1]` and water velocity (m/s) at vertex `k`.
    pub fn set_submerged(&mut self, k: usize, frac: f32, flow: Vec3A) {
        self.wet.set_submerged(k, frac, flow);
        if frac > 0. && self.rest.asleep {
            self.wake();
        }
    }
    /// Clears submersion and water flow before a fresh world water query.
    pub fn clear_submersion(&mut self) {
        self.wet.clear_submersion();
    }
    /// Sets direct solar irradiance (W/m², e.g. `900` in clear sun, `0` in shade) for drying.
    pub fn set_sun(&mut self, wm2: f32) {
        if wm2.is_finite() {
            self.env_sun_wm2 = wm2.max(0.);
        }
    }
    /// Sets ambient specific humidity (kg/kg), air temperature (K) and solar irradiance (W/m²).
    pub fn set_environment(&mut self, humidity: f32, temp_k: f32, sun_wm2: f32) {
        if humidity.is_finite() {
            self.env_humidity = humidity.max(0.);
        }
        if temp_k.is_finite() && temp_k > 0. {
            self.env_temp_k = temp_k;
        }
        self.set_sun(sun_wm2);
    }
    /// Enables or disables cloth self-collision.
    pub fn set_self_collide(&mut self, on: bool) {
        self.near.enabled = on;
        self.solver.self_collide = on;
    }
    /// Pure floating-origin shift of coordinates without waking sleeping cloth.
    pub fn rebase(&mut self, by: DVec3) {
        self.x.iter_mut().for_each(|x| *x += by);
        self.mid += by;
        self.rest.mark.iter_mut().for_each(|x| *x += by);
        self.rest.poses.iter_mut().for_each(|(at, _)| *at += by);
        self.revision = self.revision.wrapping_add(1);
    }
    /// Rigidly rotates by `delta_rot` around `pivot` and translates by `delta_pos`,
    /// clearing velocities while rotating warm-start caches so relocations never spike strain.
    pub fn transform(&mut self, delta_pos: DVec3, delta_rot: DQuat, pivot: DVec3) {
        for x in &mut self.x {
            *x = pivot + delta_rot * (*x - pivot) + delta_pos;
        }
        self.mid = pivot + delta_rot * (self.mid - pivot) + delta_pos;
        let q = delta_rot.as_quat();
        for k in 0..self.pushed.len() {
            self.pushed.set(k, q * self.pushed.get(k));
        }
        for r in &mut self.rests {
            r.normal = q * r.normal;
            r.rub = q * r.rub;
            r.beside = None;
        }
        self.weave.rotate_caches(q);
        self.near.reset();
        self.touches.clear();
        self.leans.clear();
        self.calm = 0.;
        self.wake();
        self.revision = self.revision.wrapping_add(1);
    }
    /// Zeros velocities and all warm-start caches, resets adaptive substepping, and wakes cloth.
    pub fn reset_motion(&mut self) {
        self.weave.reset_caches();
        self.air.reset();
        self.near.reset();
        self.pushed.fill(0.);
        self.rests.clear();
        self.touches.clear();
        self.leans.clear();
        self.split = 1;
        self.calm = 0.;
        self.split_hold = 0.;
        self.since_drop = f32::INFINITY;
        self.step = 0.;
        self.first = true;
        self.wake();
        self.revision = self.revision.wrapping_add(1);
    }
    /// The mean place of all points.
    pub fn middle(&self) -> DVec3 {
        let count = self.weave.sheet.count();
        if count == 0 {
            return self.mid;
        }
        let there = (0..self.x.len()).filter(|k| self.weave.area[*k] > 0.);
        there.map(|k| self.x[k]).sum::<DVec3>() / count as f64
    }
    /// `dt` seconds in steps of at most `most`, with gravity `g`, among `solids`.
    ///
    /// Cloth that rests costs nothing until a body near it, a hand or the wind
    /// moves, or [`Cloth::wake`] is called. The bodies feel it all the same.
    pub fn tick(&mut self, dt: f32, most: f32, g: Vec3A, solids: &mut [Solid]) {
        if !(dt > 0. && dt.is_finite()) {
            return;
        }
        self.last = dt;
        self.near.enabled = self.solver.self_collide;
        if self.rest.asleep {
            if !self.disturbed(dt, g, solids) {
                if self.wet.is_active() {
                    let wind_speed = self.gust().length();
                    let changed = self.wet.step_with_sun(
                        dt,
                        &self.edges,
                        self.near.cell,
                        &self.weave.fabric,
                        &self.wet_params,
                        wind_speed,
                        self.env_humidity,
                        self.env_temp_k,
                        self.env_sun_wm2,
                    );
                    if changed {
                        self.weave
                            .apply_wet(&self.wet, &self.wet_params, &self.fixed_locked);
                        self.wet.mark_applied();
                        self.revision = self.revision.wrapping_add(1);
                    }
                }
                for (s, (push, twist)) in solids.iter_mut().zip(&self.rest.gave) {
                    let turn = s.turn.as_quat();
                    (s.push, s.twist) = (turn * *push * dt, turn * *twist * dt);
                }
                return;
            }
            self.wake();
        }
        self.run(dt, most, g, solids);
        self.settle(dt, g, solids);
    }
    /// The same cloth with its places told from somewhere else.
    pub fn shift(&mut self, by: DVec3) {
        self.x.iter_mut().for_each(|x| *x += by);
        self.mid += by;
        self.wake();
        self.revision = self.revision.wrapping_add(1);
    }
    /// The bodies come in another order from now on: `to` tells for each of the last tick
    /// which it is.
    #[cfg(test)]
    pub(crate) fn renumber(&mut self, to: &[Option<usize>]) {
        if self.rest.asleep {
            self.wake();
        }
        self.rests.retain_mut(|r| {
            let now = to.get(r.body as usize).copied().flatten();
            now.inspect(|k| r.body = *k as u32).is_some()
        });
        let old = std::mem::take(&mut self.rest.gave);
        for (gave, k) in old.iter().zip(to).filter_map(|(g, k)| Some((*g, (*k)?))) {
            let all = &mut self.rest.gave;
            all.resize(all.len().max(k + 1), Default::default());
            all[k] = gave;
        }
    }
    /// Like [`Cloth::renumber`], keeping a sleeping cloth asleep when all bodies it was
    /// touching or pinned to remain and no newly listed body is close enough to touch it.
    pub(crate) fn renumber_for(&mut self, to: &[Option<usize>], solids: &[Solid]) {
        let was_asleep = self.rest.asleep;
        if was_asleep {
            let lost_active = to.iter().enumerate().any(|(old_b, mapped)| {
                if mapped.is_some() {
                    return false;
                }
                let touched = self
                    .rests
                    .iter()
                    .any(|r| r.body as usize == old_b && r.load + r.firm > 0.);
                let pushed = self
                    .rest
                    .gave
                    .get(old_b)
                    .is_some_and(|g| g.0 != Vec3A::ZERO || g.1 != Vec3A::ZERO);
                let pinned = self.pins.iter().any(|p| {
                    !p.torn && (p.solid == old_b || p.blend.is_some_and(|(sb, _, _)| sb == old_b))
                });
                touched || pushed || pinned
            });
            if lost_active {
                self.wake();
            }
        }
        self.rests.retain_mut(|r| {
            let now = to.get(r.body as usize).copied().flatten();
            now.inspect(|k| r.body = *k as u32).is_some()
        });
        let old_gave = std::mem::take(&mut self.rest.gave);
        self.rest.gave.resize(solids.len(), Default::default());
        for (gave, k) in old_gave
            .iter()
            .zip(to)
            .filter_map(|(g, k)| Some((*g, (*k)?)))
        {
            if k < self.rest.gave.len() {
                self.rest.gave[k] = gave;
            }
        }
        if self.rest.asleep {
            let old_poses = std::mem::take(&mut self.rest.poses);
            let mut new_poses: Vec<Option<(DVec3, DQuat)>> = vec![None; solids.len()];
            for (pose, k) in old_poses
                .iter()
                .zip(to)
                .filter_map(|(p, k)| Some((*p, (*k)?)))
            {
                if k < new_poses.len() {
                    new_poses[k] = Some(pose);
                }
            }
            let (mid, wide) = (
                self.mid,
                self.weave.sheet.size.iter().sum::<usize>() as f32 * self.near.cell,
            );
            let mut new_close = false;
            self.rest.poses = new_poses
                .into_iter()
                .zip(solids)
                .map(|(old, s)| match old {
                    Some(pose) => pose,
                    None => {
                        let away = (s.at - mid).length() as f32 - s.form.reach() - 0.5 * wide;
                        if away < 0. {
                            new_close = true;
                        }
                        (s.at, s.turn)
                    }
                })
                .collect();
            if new_close {
                self.wake();
            }
        }
    }
    /// How far some points could go against a direction before they touch a body or
    /// another part of the cloth, m.
    pub(crate) fn rooms(&self) -> impl Iterator<Item = (usize, Vec3A, f32)> {
        let thick = self.weave.fabric.thick as f32;
        let bodies = self.rests.iter().filter_map(|r| Some((r.at, r.beside?)));
        let bodies = bodies.flat_map(|(at, b)| {
            let went = |i: usize| self.weave.go.get(at[i] as usize) * b.by[i];
            let gap = b.gap + b.out.dot(went(0) + went(1) + went(2) - b.was);
            at.map(|k| (k as usize, b.out, gap))
        });
        let all = bodies.chain(self.near.rooms(&self.x));
        all.map(move |(k, out, gap)| (k, out, (gap - thick).max(0.)))
    }
    /// Whether it sleeps.
    pub fn rests(&self) -> bool {
        self.rest.asleep
    }
    pub fn wake(&mut self) {
        self.rest.asleep = false;
        self.rest.since = 0.;
        self.rest.looks = 0;
        self.rest.mark.clear();
        self.rest.poses.clear();
        self.rest.gave.clear();
        self.rest.wind = Vec3A::ZERO;
        self.rest.gravity = Vec3A::ZERO;
    }
    /// Mean wind over the cloth, m/s.
    fn gust(&self) -> Vec3A {
        let total_area: f32 = self.weave.area.iter().sum();
        if total_area <= 0. {
            return Vec3A::ZERO;
        }
        (0..self.x.len())
            .map(|k| self.air.wind.get(k) * self.weave.area[k])
            .sum::<Vec3A>()
            / total_area
    }
    fn disturbed(&self, dt: f32, g: Vec3A, solids: &[Solid]) -> bool {
        let thick = self.weave.fabric.thick;
        let gust = self.gust();
        let g_len = g.length().max(1e-3);
        let grav_changed =
            (g - self.rest.gravity).length() > 1e-3 * self.rest.gravity.length().max(1.);
        // Pa, against what the cloth weighs under the place's gravity.
        let change = (gust * gust.length() - self.rest.wind * self.rest.wind.length()).length()
            * self.air.density;
        if solids.len() != self.rest.poses.len()
            || grav_changed
            || self.wet_dirty
            || (self.wet.is_active() && self.wet.submerged.iter().any(|&s| s > 0.))
            || change > 0.1 * self.weave.fabric.weight as f32 * g_len
            || self
                .held
                .iter()
                .any(|(_, to)| to.length() > 0.5 * thick as f32)
        {
            return true;
        }
        let (mid, wide) = (
            self.mid,
            self.weave.sheet.size.iter().sum::<usize>() as f32 * self.near.cell,
        );
        solids
            .iter()
            .zip(&self.rest.poses)
            .enumerate()
            .any(|(b, (s, (at, turn)))| {
                let pinned = self.pins.iter().any(|p| {
                    !p.torn && (p.solid == b || p.blend.is_some_and(|(sb, _, _)| sb == b))
                });
                let round = s.form.reach().min(wide);
                let away = (s.at - mid).length() as f32
                    - s.form.reach()
                    - 0.5 * wide
                    - s.speed.length() * dt;
                let moved = s.at.distance(*at)
                    + s.turn.angle_between(*turn) * round as f64
                    + f64::from(s.speed.length() + s.spin.length() * round) * f64::from(dt);
                (pinned || away < 0.) && moved > 0.25 * thick
            })
    }
    /// Looks from time to time whether anything moved.
    fn settle(&mut self, dt: f32, g: Vec3A, solids: &[Solid]) {
        // Pendulum period scales as 1/sqrt(g); lengthen the sleep check window in low gravity
        // so a slowly swinging drape does not sleep prematurely near a turning point.
        let g_scale = (STANDARD_GRAVITY as f32 / g.length().max(1e-3))
            .sqrt()
            .clamp(0.5, 2. * 2.);
        let period = self.solver.sleep_period.max(1e-3) * g_scale;
        let looks_needed = self.solver.sleep_looks.max(1);
        let r = &mut self.rest;
        r.since += dt;
        r.gave.resize(solids.len(), Default::default());
        for (gave, s) in r.gave.iter_mut().zip(solids) {
            let back = s.turn.as_quat().inverse();
            *gave = (gave.0 + back * s.push, gave.1 + back * s.twist);
        }
        if r.since < period * (1. - 1e-3) {
            return;
        }
        // Less than what anybody sees in the time between two looks, but for a few
        // points that still tremble. At corners of a body that never quite ends.
        let least = 0.5 * self.weave.fabric.thick + 0.01 * self.near.cell as f64;
        let went = |of: f64| {
            self.x
                .iter()
                .zip(&r.mark)
                .filter(|(a, b)| a.distance(**b) > of * least)
                .count()
        };
        let count = self.weave.sheet.count();
        let still = count == 0
            || (r.mark.len() == self.x.len() && went(10.) * 100 <= count && went(2.) * 5 < count);
        r.looks = if still { r.looks + 1 } else { 0 };
        if r.looks >= looks_needed {
            r.asleep = true;
            r.gravity = g;
            r.poses.clear();
            r.poses.extend(solids.iter().map(|s| (s.at, s.turn)));
            r.gave
                .iter_mut()
                .for_each(|g| *g = (g.0 / r.since, g.1 / r.since));
            r.mark.clear();
            self.weave.speed.fill(0.);
            self.rest.wind = self.gust();
            return;
        }
        r.mark.clone_from(&self.x);
        r.since = 0.;
        r.gave.fill(Default::default());
    }
    /// Synchronizes vertex inverse-mass locks for `Pin::fixed` pins, restoring original
    /// mass whenever a fixed pin is removed or torn.
    fn sync_fixed_pins(&mut self) {
        for (k, locked) in self.fixed_locked.iter_mut().enumerate() {
            if *locked && !self.pins.iter().any(|p| p.point == k && p.fixed && !p.torn) {
                self.weave.weigh(k, self.fixed_light[k]);
                *locked = false;
                if self.wet.is_active() {
                    self.wet_dirty = true;
                }
            }
        }
        for p in &self.pins {
            if p.fixed && !p.torn && !self.fixed_locked[p.point] {
                self.fixed_light[p.point] = self.weave.light[p.point];
                self.fixed_locked[p.point] = true;
                self.weave.weigh(p.point, 0.);
            }
        }
    }
    fn run(&mut self, dt: f32, most: f32, g: Vec3A, solids: &mut [Solid]) {
        if self.weave.sheet.count() == 0 {
            return;
        }
        self.sync_fixed_pins();
        if self.wet.is_active() || self.wet_dirty {
            let wind_speed = self.gust().length();
            let changed = self.wet.step_with_sun(
                dt,
                &self.edges,
                self.near.cell,
                &self.weave.fabric,
                &self.wet_params,
                wind_speed,
                self.env_humidity,
                self.env_temp_k,
                self.env_sun_wm2,
            );
            if changed || self.wet_dirty {
                self.weave
                    .apply_wet(&self.wet, &self.wet_params, &self.fixed_locked);
                self.wet.mark_applied();
                self.wet_dirty = false;
            }
        }
        for t in [&mut self.weave.warp, &mut self.weave.weft] {
            t.buckle_strain = self.physics.buckle_strain;
            t.crush_cubic = self.physics.crush_cubic;
            t.turns = self.solver.thread_turns;
            t.tol = self.solver.thread_tol;
        }
        let (min_step, max_step) = self.solver.step_bounds();
        let most = if most > 0. && most.is_finite() {
            most
        } else {
            max_step
        };
        let most = most.min(self.weave.longest());
        let max_split = self.solver.max_substeps.max(1);
        self.split = self.split.clamp(1, max_split);
        // What is longer by a rounding is not longer.
        let base = (dt / most * (1. - 1e-4)).ceil().max(1.) as usize;
        let base_h = dt / base as f32;
        let steps = base.saturating_mul(self.split).max(base);
        let h = dt / steps as f32;
        if self.step > 0. && self.step != h {
            let ratio = h / self.step;
            let max_jump = self.solver.max_step_jump.max(1.);
            if ratio > max_jump || ratio < 1. / max_jump {
                // Extreme step jump: discard warm-start displacements and air history instead
                // of amplifying residuals across orders of magnitude.
                self.weave.stretch_time(0.);
                self.air.reset();
                self.pushed.fill(0.);
            } else {
                // Modest step changes scale warm-start displacements exactly by ratio².
                self.weave.stretch_time(ratio);
                scale(&mut self.pushed, ratio * ratio);
            }
        }
        self.step = h;
        self.weave.begin(&self.x, std::mem::take(&mut self.first));
        with(Turn(&mut self.weave));
        self.weave.go.fill(0.);
        self.air.push = Vec3A::ZERO;
        let mid = self.middle();
        for (k, x) in self.x.iter().enumerate() {
            if self.weave.area[k] > 0. {
                self.start.set(k, (*x - mid).as_vec3a());
            }
        }
        self.place.clone_from(&self.start);
        self.from.clone_from(&self.start);
        self.near.moved(mid - self.mid);
        self.mid = mid;
        for s in solids.iter_mut() {
            (s.push, s.twist) = (Vec3A::ZERO, Vec3A::ZERO);
            (s.gone, s.turned) = (Vec3A::ZERO, Quat::IDENTITY);
        }
        let meet_period = self.solver.meet_period;
        let often = ((meet_period / h).round() as usize).max(1);
        for s in 0..steps {
            if s % often == 0 {
                self.meet(solids, mid, h * often.min(steps - s) as f32);
            }
            with(Predict(&mut self.weave, &self.pushed, h, g));
            if self.air.density > 0. {
                let w = &mut self.weave;
                let (air, physics, place) = (&mut self.air, &self.physics, &self.from);
                with(Blow {
                    air,
                    physics,
                    place,
                    speed: &w.speed,
                    light: &w.light,
                    gone: &w.gone,
                    go: &mut w.go,
                    h,
                });
            }
            if self.wet.is_active() {
                let w = &mut self.weave;
                let fabric = w.fabric;
                let n_wet = self.x.len().min(self.wet.submerged.len());
                for k in 0..n_wet {
                    let sub = self.wet.submerged[k];
                    let light = w.light[k];
                    if sub <= 0. || light <= 0. {
                        continue;
                    }
                    let g_eff = self.wet.effective_gravity(k, g, &fabric, &self.wet_params);
                    let accel_scale =
                        self.wet
                            .submerged_accel_scale(k, w.area[k], light, &self.wet_params);
                    let gone = w.gone.get(k);
                    let pred = w.go.get(k) + (g_eff * accel_scale - g) * (h * h);
                    let v = (pred - gone) / h;
                    let normal = w.normal.get(k);
                    let v_new = self.wet.water_drag_step(
                        k,
                        v,
                        normal,
                        w.area[k],
                        light,
                        h,
                        &self.wet_params,
                    );
                    w.go.set(k, gone + v_new * h);
                }
            }
            for &(k, to) in &self.held {
                self.weave.go.set(k, to * ((s + 1) as f32 / steps as f32));
            }
            for p in &self.pins {
                if !p.torn && p.fixed && p.solid < solids.len() {
                    let (at_a, turn_a) = solids[p.solid].pose_after(mid, h);
                    let target = if let Some((solid_b, arm_b, wb)) = p.blend {
                        if solid_b < solids.len() {
                            let (at_b, turn_b) = solids[solid_b].pose_after(mid, h);
                            let wb = wb.clamp(0., 1.);
                            (at_a + turn_a * p.arm) * (1. - wb) + (at_b + turn_b * arm_b) * wb
                        } else {
                            at_a + turn_a * p.arm
                        }
                    } else {
                        at_a + turn_a * p.arm
                    };
                    self.weave.go.set(p.point, target - self.start.get(p.point));
                }
            }
            self.odd = !self.odd;
            solids.iter_mut().for_each(|s| s.speed += s.fall * h);
            let count = self.reach(solids, mid, h);
            self.tie(solids, mid, h);
            with(Relax(&mut self.weave, h, self.odd));
            self.pending_tears.clear();
            self.pull(solids, h);
            if self.tear_params.enabled && self.weave.can_tear {
                let newly_torn =
                    self.weave
                        .check_tears(h, self.physics.tear_window, &self.tear_params);
                self.pending_tears.extend(newly_torn);
            }
            self.press(solids, count, h);
            let press_moved = !self.touches.is_empty();
            solids.iter_mut().for_each(|s| s.go(h));
            let w = &mut self.weave;
            with(Add(&self.start, &w.go, &mut self.place));
            self.near.gate_with(
                &self.start,
                &mut self.place,
                &mut w.go,
                &w.light,
                &self.from,
                press_moved,
            );
            self.from.clone_from(&self.place);
            // Damp only vertices touching or leaning on a solid (relative to that solid's
            // velocity), or layers resting in self-contact (relative to the opposing layer),
            // plus micro-tremble during genuine sleep settling.
            let settling = self.rest.looks > 0;
            self.contact_mask.fill(0.);
            self.contact_vel.fill(0.);
            let mut any_contact = false;
            for t in &self.touches[count..] {
                if t.load <= 0. {
                    continue;
                }
                any_contact = true;
                let (mut v_pos, mut w_pos, mut v_neg, mut w_neg) =
                    (Vec3A::ZERO, 0f32, Vec3A::ZERO, 0f32);
                for i in 0..4 {
                    let k = t.at[i];
                    let v = (self.weave.go.get(k) - self.weave.gone.get(k)) / h;
                    if t.by[i] > 0. {
                        v_pos += v * t.by[i];
                        w_pos += t.by[i];
                    } else if t.by[i] < 0. {
                        v_neg += v * -t.by[i];
                        w_neg += -t.by[i];
                    }
                }
                let other_for_pos = if w_neg > 0. {
                    v_neg / w_neg
                } else {
                    Vec3A::ZERO
                };
                let other_for_neg = if w_pos > 0. {
                    v_pos / w_pos
                } else {
                    Vec3A::ZERO
                };
                for i in 0..4 {
                    if t.by[i] != 0. {
                        let k = t.at[i];
                        self.contact_mask[k] = 1.;
                        self.contact_vel.set(
                            k,
                            if t.by[i] > 0. {
                                other_for_pos
                            } else {
                                other_for_neg
                            },
                        );
                    }
                }
            }
            for t in &self.touches[..count] {
                if t.body == NONE || t.load <= 0. {
                    continue;
                }
                any_contact = true;
                let solid = &solids[t.body];
                let bv = solid.speed + solid.spin.cross(t.arm);
                for i in 0..3 {
                    if t.by[i] > 0. {
                        let k = t.at[i];
                        self.contact_mask[k] = 1.;
                        self.contact_vel.set(k, bv);
                    }
                }
            }
            for l in &self.leans {
                if self.rests[l.from as usize].firm <= 0. {
                    continue;
                }
                any_contact = true;
                let k = self.rests[l.from as usize].at[0] as usize;
                let solid = &solids[l.body];
                let bv = solid.speed + solid.spin.cross(l.arm);
                self.contact_mask[k] = 1.;
                self.contact_vel.set(k, bv);
            }
            if any_contact {
                // Spread contact settling across a small local neighborhood (3 edges) around
                // active contacts so loaded cloth patches (e.g. a hammock around a resting body)
                // settle without damping distant free-hanging cloth tails.
                for _ in 0..3 {
                    for &[a, c] in &self.edges {
                        let (a, c) = (a as usize, c as usize);
                        let (ma, mc) = (self.contact_mask[a], self.contact_mask[c]);
                        if ma * 0.5 > mc {
                            self.contact_mask[c] = ma * 0.5;
                            self.contact_vel.set(c, self.contact_vel.get(a));
                        } else if mc * 0.5 > ma {
                            self.contact_mask[a] = mc * 0.5;
                            self.contact_vel.set(a, self.contact_vel.get(c));
                        }
                    }
                }
            }
            with(Settle(
                &mut self.weave,
                &self.contact_mask,
                &self.contact_vel,
                h,
                self.solver.calm_speed,
                self.solver.calm_time,
                settling,
            ));
            if self.wet.is_active() && self.wet_params.wet_damping > 0. {
                let wd = self.wet_params.wet_damping;
                let n_wet = self.x.len().min(self.wet.level.len());
                let (mut v_sum, mut v_cnt) = (Vec3A::ZERO, 0.0f32);
                for k in 0..n_wet {
                    if self.weave.area[k] > 0. {
                        v_sum += self.weave.speed.get(k);
                        v_cnt += 1.;
                    }
                }
                let v_mean = if v_cnt > 0. {
                    v_sum / v_cnt
                } else {
                    Vec3A::ZERO
                };
                for k in 0..n_wet {
                    let w_lvl = self.wet.level[k];
                    if w_lvl > 0. && self.weave.light[k] > 0. {
                        let v_ref = if self.contact_mask[k] > 0.5 {
                            self.contact_vel.get(k)
                        } else {
                            v_mean
                        };
                        let v = self.weave.speed.get(k);
                        let damp = 1. / (1. + wd * w_lvl * h);
                        self.weave.speed.set(k, v_ref + (v - v_ref) * damp);
                    }
                }
            }
            if !self.pending_tears.is_empty() {
                let torn = std::mem::take(&mut self.pending_tears);
                self.sync_after_link_tears(&torn);
                self.pending_tears = torn;
                self.pending_tears.clear();
                if s + 1 < steps {
                    self.meet(solids, mid, h * often.min(steps - (s + 1)) as f32);
                }
            }
        }
        // Evaluate excess link strain on links heavily loaded at the base substep `base_h`,
        // with smooth `dt`-based calm decay and exponential hold backoff when stepping down
        // immediately re-triggers, so heavy loads at 15 Hz settle without oscillating while
        // momentary storm gusts return promptly once calm.
        let over = with(End(&mut self.weave, base_h));
        let (calm_strain, split_strain) = self.solver.strain_bounds();
        let base_hold = self.solver.calm_hold.max(dt);
        if self.split_hold < base_hold {
            self.split_hold = base_hold;
        }
        self.since_drop = (self.since_drop + dt).min(100.);
        if self.since_drop > 2. * self.split_hold {
            self.split_hold = base_hold;
        }
        if over > split_strain {
            self.calm = 0.;
        } else if over < calm_strain {
            self.calm += dt;
        } else {
            self.calm = (self.calm - dt).max(0.);
        }
        if over > split_strain && h > min_step && self.split < max_split {
            if self.since_drop < 2. * self.split_hold {
                let max_hold = self.solver.split_hold_max.max(1.) * base_hold;
                self.split_hold = (2. * self.split_hold).min(max_hold);
            }
            self.split = (self.split * 2).min(max_split);
            self.calm = 0.;
        } else if self.calm > self.split_hold && self.split > 1 {
            (self.split, self.calm, self.since_drop) = (self.split / 2, 0., 0.);
        }
        for k in 0..self.x.len() {
            self.x[k] += self.weave.go.get(k).as_dvec3();
        }
        self.revision = self.revision.wrapping_add(1);
    }
    /// Finds what of the cloth can meet a body within `dt` seconds.
    fn meet(&mut self, solids: &[Solid], mid: DVec3, dt: f32) {
        std::mem::swap(&mut self.old_rests, &mut self.rests);
        self.rests.clear();
        self.old_rests.retain(|r| r.load + r.firm > 0.);
        let key = |r: &Rest| (r.body, r.part, r.at);
        self.old_rests.sort_unstable_by_key(key);
        let thick = self.weave.fabric.thick as f32;
        let body_near = self.solver.body_near;
        // A thread that snaps tight makes what stood as quick as what is around it, within
        // a step.
        self.quickest.clear();
        self.quickest
            .extend((0..self.x.len()).map(|k| self.weave.speed.get(k).length()));
        for _ in 0..3 {
            for [a, c] in self.edges.iter().map(|e| e.map(|k| k as usize)) {
                let most = self.quickest[a].max(self.quickest[c]);
                (self.quickest[a], self.quickest[c]) = (most, most);
            }
        }
        let quickest = &self.quickest;
        let quick =
            |k: usize, s: &Solid, arm: Vec3A| quickest[k] + (s.speed + s.spin.cross(arm)).length();
        self.far.resize(self.x.len(), 0.);
        // As long as a side across a cell. Its ends are as far as that from what it meets.
        let side = (1. + 0.5) * self.near.cell;
        for (b, s) in solids.iter().enumerate() {
            let (at, turn) = s.pose(mid);
            let back = turn.inverse();
            let reach = s.form.reach();
            let first = self.rests.len();
            // What is hooked to it lies on it as it is hooked.
            let tied = |k: usize| {
                self.pins.iter().any(|p| {
                    p.point == k
                        && !p.torn
                        && (p.cord <= 0. || p.fixed)
                        && (p.solid == b || p.blend.is_some_and(|(sb, _, _)| sb == b))
                })
            };
            for (k, far) in self.far.iter_mut().enumerate() {
                *far = f32::INFINITY;
                if self.weave.area[k] == 0. {
                    continue;
                }
                let arm = self.from.get(k) - at;
                // How far it may come nearer, with room for what speeds it up, and
                // whatever beside something that leans may lean as well.
                let room = thick + (quick(k, s, arm) * (1. + 0.5) + 10. * dt) * dt;
                let room = room.max(2. * thick + body_near * self.near.cell);
                if arm.length() > reach + room + side {
                    continue;
                }
                let gap = s.form.gap(back * arm, thick).0;
                *far = gap - room;
                if gap < room && !tied(k) {
                    self.rests.push(Rest::new(b, Part::Point, [k as u32; 3]));
                }
            }
            // Cloth hangs over edges and corners (including small balls whose radius is
            // comparable to a cell) that none of its points meets.
            let over_edges = match s.form {
                Form::None | Form::Floor | Form::Relief(_) => false,
                Form::Ball(r) => r < 2. * self.near.cell,
                _ => true,
            };
            if over_edges {
                let far = &self.far;
                let near = |k: &u32| far[*k as usize] < side;
                // By 1-Lipschitz convexity of solid SDFs, the minimum gap along `[a, c]` is at
                // least `(gap(a) + gap(c) - |c - a|) / 2`. Since `far[k] = gap(k) - room(k)`
                // already subtracts each endpoint's velocity-expanded margin, requiring
                // `far[a] + far[c] < |c - a| + 2 * thick` is exact even on triangle diagonals.
                for &[a, c] in self.edges.iter().filter(|e| {
                    if !near(&e[0]) || !near(&e[1]) {
                        return false;
                    }
                    let edge_len =
                        (self.from.get(e[1] as usize) - self.from.get(e[0] as usize)).length();
                    far[e[0] as usize] + far[e[1] as usize] < edge_len + 2. * thick
                }) {
                    self.rests.push(Rest::new(b, Part::Edge, [a, c, c]));
                }
                self.corner_close.resize(self.x.len(), false);
                let corner_base = 2. * self.near.cell + thick;
                for i in 0..s.form.corners() {
                    let corner = at + turn * s.form.corner(i);
                    let mut any_close = false;
                    for k in 0..self.x.len() {
                        if far[k] < side {
                            let off = self.from.get(k) - corner;
                            let lim = corner_base + quick(k, s, corner - at) * (1. + 0.5) * dt;
                            let ok = off.length_squared() < lim * lim;
                            self.corner_close[k] = ok;
                            any_close |= ok;
                        } else {
                            self.corner_close[k] = false;
                        }
                    }
                    if !any_close {
                        continue;
                    }
                    let close = &self.corner_close;
                    for t in self.sides.iter().filter(|t| {
                        close[t[0] as usize] && close[t[1] as usize] && close[t[2] as usize]
                    }) {
                        self.rests.push(Rest::new(b, Part::Corner(i as u32), *t));
                    }
                }
            }
            for r in &mut self.rests[first..] {
                if let Ok(k) = self.old_rests.binary_search_by_key(&key(r), key) {
                    *r = self.old_rests[k];
                }
            }
        }
    }
    /// Where all that is tied is held in a step.
    fn tie(&mut self, solids: &[Solid], mid: DVec3, h: f32) {
        self.ends.clear();
        self.ends
            .extend(solids.iter().map(|s| s.pose_after(mid, h)));
        self.ties.clear();
        for p in self.pins.iter().filter(|p| !p.torn && !p.fixed) {
            let (at, turn) = self.ends[p.solid];
            let arm = turn * p.arm;
            let firm = firm(p.firm, &solids[p.solid], arm, h, 1.);
            let to = at + arm - self.start.get(p.point);
            self.ties.push(Tie {
                at: p.point,
                to,
                cord: p.cord,
                firm,
                rub: 0.,
                from: Vec3A::ZERO,
                pull: Vec3A::ZERO,
            });
        }
        // Something heavy in the cloth pushes its threads as firmly as they pull. The
        // side of a body is a cord from far outside.
        self.count.clear();
        self.count.resize(solids.len(), 0.);
        self.leans.iter().for_each(|l| self.count[l.body] += 1.);
        let ease = self.solver.body_ease;
        let lean_far = self.solver.lean_far;
        let eyelet_firm = self.physics.eyelet_firm;
        let max_push = self.solver.max_push_speed;
        let fabric_grip = self.weave.fabric.grip[1] as f32;
        let thick = self.weave.fabric.thick as f32;
        for l in &self.leans {
            let s = &solids[l.body];
            // How far it may still go. What leans already stays where it is and comes
            // out slowly, and so does what is too deep, at a walk.
            let deep = if l.held > 0. {
                (l.over - thick).max((l.over - thick) * ease)
            } else {
                l.over - 0.5 * thick
            };
            let deep = deep.max(-max_push * h);
            let rest = &self.rests[l.from as usize];
            let grip = (fabric_grip * s.grip).max(0.).sqrt();
            self.ties.push(Tie {
                at: rest.at[0] as usize,
                to: l.was + l.normal * (lean_far - deep),
                cord: lean_far,
                firm: firm(eyelet_firm, s, l.arm, h, self.count[l.body]),
                rub: grip * l.held,
                from: l.was,
                pull: Vec3A::ZERO,
            });
        }
        self.weave.tie_buf(&mut self.ties, h);
    }
    /// What the ties pulled at the bodies, and which of them tear.
    fn pull(&mut self, solids: &mut [Solid], h: f32) {
        let w = &mut self.weave;
        let tear_window = self.physics.tear_window;
        let scrap_share = self.physics.scrap_share;
        let mut eyelet_notches: Vec<(usize, Vec3A)> = vec![];
        for (i, p) in self
            .pins
            .iter_mut()
            .filter(|p| !p.torn && !p.fixed)
            .enumerate()
        {
            let tie = w.ties[i];
            p.load += (tie.pull - p.load) * (h / (h + tear_window));
            p.torn = p.load.length() > p.strength;
            if p.torn {
                if p.cord > 0. {
                    let (k, go) = (p.point, w.go.get(p.point));
                    // It leaves with the speed of its point, and that keeps its own.
                    let mass = w.tear(k, scrap_share);
                    let speed = (go - w.gone.get(k)) / h;
                    let at = go - tie.to;
                    p.scrap = Some(Scrap { mass, at, speed });
                }
                if self.tear_params.eyelet_notch {
                    eyelet_notches.push((p.point, p.load));
                }
            }
            let s = &mut solids[p.solid];
            let (arm, push) = (s.turned * (s.turn.as_quat() * p.arm), tie.pull * -h);
            s.push += push;
            s.twist += arm.cross(push);
            s.speed += push * s.light;
            s.spin += s.loose * arm.cross(push);
        }
        let ties = &self.weave.ties[self.weave.ties.len() - self.leans.len()..];
        for (l, tie) in self.leans.iter().zip(ties) {
            self.rests[l.from as usize].firm = l.normal.dot(tie.pull).max(0.);
            let (s, push) = (&mut solids[l.body], tie.pull * -h);
            s.push += push;
            s.twist += l.arm.cross(push);
            s.speed += push * s.light;
            s.spin += s.loose * l.arm.cross(push);
        }
        for (pt, load) in eyelet_notches {
            self.queue_eyelet_notch(pt, load);
        }
    }
    /// Breaks the intact link incident to a ripped eyelet most aligned with the tearing pull
    /// in `self.weave` and queues its topology synchronization for after `Settle`, keeping
    /// current-substep `rests` indices valid during `press` and `Settle`.
    fn queue_eyelet_notch(&mut self, point: usize, load: Vec3A) {
        let [nu, nv] = self.weave.sheet.size;
        let (pi, pj) = (point % self.weave.wide, point / self.weave.wide);
        if pi >= nu || pj >= nv {
            return;
        }
        let pull_dir = load.try_normalize().unwrap_or(Vec3A::ZERO);
        let p0 = self.x[point];
        let mut best: Option<(f32, usize, usize, usize)> = None;
        let mut consider = |li: usize, lj: usize, axis: usize, other: usize| {
            if self.weave.link_torn(li, lj, axis) || self.weave.area[other] <= 0. {
                return;
            }
            let dir = (self.x[other] - p0).as_vec3a().normalize_or_zero();
            let score = dir.dot(pull_dir).abs();
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, li, lj, axis));
            }
        };
        if pi + 1 < nu {
            consider(pi, pj, 0, self.weave.at(pi + 1, pj));
        } else if self.weave.sheet.wrap[0] {
            consider(pi, pj, 0, self.weave.at(0, pj));
        }
        if pi > 0 {
            consider(pi - 1, pj, 0, self.weave.at(pi - 1, pj));
        } else if self.weave.sheet.wrap[0] {
            consider(nu - 1, pj, 0, self.weave.at(nu - 1, pj));
        }
        if pj + 1 < nv {
            consider(pi, pj, 1, self.weave.at(pi, pj + 1));
        }
        if pj > 0 {
            consider(pi, pj - 1, 1, self.weave.at(pi, pj - 1));
        }
        if let Some((_, li, lj, axis)) = best {
            let notch = self.tear_params.notch_factor;
            if self.weave.tear_link(li, lj, axis, notch) {
                self.pending_tears.push((li, lj, axis));
            }
        }
    }
    /// All contacts with bodies in a step, from where each point is when it begins.
    /// How many there are.
    fn reach(&mut self, solids: &[Solid], mid: DVec3, h: f32) -> usize {
        let w = &mut self.weave;
        let thick = w.fabric.thick as f32;
        let fabric_grip = w.fabric.grip[1] as f32;
        let near = self.solver.body_near * self.near.cell;
        let ease = self.solver.body_ease;
        let body_light = self.solver.body_light;
        let kept = self.solver.body_kept;
        let max_push = self.solver.max_push_speed;
        self.touches.clear();
        self.leans.clear();
        // Which of these each point has. Something holds a point in one way only: what
        // is tied leans on nothing, and what is between two bodies on one of them.
        self.lean.clear();
        self.lean.resize(self.x.len(), NONE);
        for p in self.pins.iter().filter(|p| !p.torn) {
            self.lean[p.point] = TIED;
        }
        self.poses.clear();
        self.poses.extend(solids.iter().map(|s| s.pose(mid)));
        self.pt_seen
            .resize(self.x.len(), (u32::MAX, 0., Vec3A::ZERO));
        for entry in &mut self.pt_seen {
            entry.0 = u32::MAX;
        }
        // Threads count on what contacts pushed in the last step. One that ends pushes
        // no more, and what holds the point from now on has to find that load at once.
        let ends = |r: &Rest, w: &mut Weave, pushed: &mut Trio| {
            let push = (r.normal * r.load + r.rub) * h * h;
            for (i, k) in r.at.into_iter().enumerate() {
                let (k, by) = (k as usize, r.by[i]);
                let more = push * (by * w.light[k]);
                w.go.set(k, w.go.get(k) - more);
                pushed.set(k, pushed.get(k) - more);
            }
        };
        for (i, r) in self.rests.iter_mut().enumerate() {
            let (s, (at, turn)) = (&solids[r.body as usize], self.poses[r.body as usize]);
            let ks = r.at.map(|k| k as usize);
            let from = |k: usize| self.start.get(k) + w.gone.get(k);
            let back = turn.inverse();
            let found = match r.part {
                Part::Point => {
                    let p0 = back * (from(ks[0]) - at);
                    let (gap, n) = s.form.gap(p0, thick);
                    self.pt_seen[ks[0]] = (r.body, gap, n);
                    Some((Vec3A::X, gap, n, [p0, p0, p0]))
                }
                Part::Edge => {
                    let s0 = self.pt_seen[ks[0]];
                    let s1 = self.pt_seen[ks[1]];
                    // On `Form::Box`, an exact cardinal-axis normal (`|n|_inf == 1`) means the
                    // closest point lies strictly in the planar interior of that face (not on a
                    // rounded edge or corner). If both endpoints share that exact planar face,
                    // convexity guarantees the segment never dips closer than its endpoints.
                    let same_box_face = matches!(s.form, Form::Box(_))
                        && s0.0 == r.body
                        && s1.0 == r.body
                        && s0.2 == s1.2
                        && s0.2.abs().max_element() >= 1. - 1e-6;
                    if same_box_face && r.load == 0. {
                        None
                    } else {
                        let own = [back * (from(ks[0]) - at), back * (from(ks[1]) - at)];
                        let too_far = if s0.0 == r.body && s1.0 == r.body && r.load == 0. {
                            let c0 = (w.go.get(ks[0]) - self.pushed.get(ks[0]) - w.gone.get(ks[0]))
                                .length();
                            let c1 = (w.go.get(ks[1]) - self.pushed.get(ks[1]) - w.gone.get(ks[1]))
                                .length();
                            let b_move = (s.speed.length() + s.spin.length() * s.form.reach()) * h;
                            let d_move = c0.max(c1) + b_move;
                            (s0.1 + s1.1 - (own[1] - own[0]).length()) * 0.5
                                > 2. * thick + near + d_move
                        } else {
                            false
                        };
                        if too_far {
                            None
                        } else {
                            s.form.over(own, thick).map(|(share, gap, n)| {
                                // Where it touches moves gently: along an edge all is as deep.
                                let share = if r.load > 0. {
                                    0.5 * (share + r.by.y)
                                } else {
                                    share
                                };
                                (
                                    Vec3A::new(1. - share, share, 0.),
                                    gap,
                                    n,
                                    [own[0], own[1], own[1]],
                                )
                            })
                        }
                    }
                }
                Part::Corner(ci) => {
                    let own = ks.map(|k| back * (from(k) - at));
                    s.form
                        .through(ci as usize, own, thick)
                        .map(|(by, gap, n)| (by, gap, n, own))
                }
            };
            let Some((by, gap, n, own)) = found else {
                if r.load != 0. || r.rub != Vec3A::ZERO {
                    ends(r, w, &mut self.pushed);
                }
                (r.load, r.rub, r.firm) = (0., Vec3A::ZERO, 0.);
                r.beside = None;
                continue;
            };
            let normal = turn * n;
            let arm = turn * (own[0] * by.x + own[1] * by.y + own[2] * by.z - n * gap);
            let goes = s.goes(arm, h);
            let sum = |of: &Trio| (0..3).map(|i| of.get(ks[i]) * by[i]).sum::<Vec3A>();
            let (gone, go) = (sum(&w.gone), sum(&w.go) - sum(&self.pushed));
            let was = gone + goes;
            r.beside = Some(Beside {
                gap,
                out: normal,
                by,
                was,
            });
            let base = gap - gap.min(thick) - normal.dot(was);
            // What is light enough for that is better off with contacts that know of
            // each other than with ties that only threads know of.
            let mut held = std::mem::take(&mut r.firm);
            if held * w.light[ks[0]] * h * h < body_light * thick {
                r.load += std::mem::take(&mut held);
            }
            let body = r.body as usize;
            // Capillary meniscus cling pulls wet cloth snugly toward contacting solids in air,
            // strictly capped by remaining positive clearance so it never drives penetration.
            if r.part == Part::Point
                && self.wet.is_active()
                && gap > thick
                && gap < 2. * thick + near
            {
                let k = ks[0];
                let light = w.light[k];
                if light > 0. {
                    let cling = self
                        .wet
                        .cling_force(k, w.area[k], &w.fabric, &self.wet_params);
                    if cling > 0. {
                        let room = (gap - thick).max(0.);
                        let pull = (cling * light * h * h).min(0.25 * thick).min(room);
                        w.go.set(k, w.go.get(k) - normal * pull);
                    }
                }
            }
            let close = held > 0. || gap + normal.dot(go - was) < 2. * thick + near;
            if r.part == Part::Point && close && self.lean[ks[0]] == NONE {
                self.lean[ks[0]] = self.leans.len();
                let from = i as u32;
                self.leans.push(Lean {
                    from,
                    body,
                    normal,
                    gap,
                    over: gap,
                    was,
                    arm,
                    held,
                });
            } else if r.part == Part::Point {
                r.load += std::mem::take(&mut held);
            }
            let mut firm = held > 0.;
            if r.part == Part::Edge {
                // Where it only bridges a round body its points ride higher by as much
                // as it sinks in between them, and need no other push.
                let ends = [ks[0], ks[1]].map(|k| {
                    let l = self.leans.get(self.lean[k])?;
                    let lies = l.body == body && l.gap < 2. * thick + 0.5 * near;
                    (lies && l.normal.dot(normal) > 0.8).then_some(self.lean[k])
                });
                if let [Some(a), Some(c)] = ends {
                    let sinks = self.leans[a].gap * by.x + self.leans[c].gap * by.y - gap;
                    for l in [a, c] {
                        let l = &mut self.leans[l];
                        l.over = l.over.min(l.gap - sinks);
                    }
                    firm = true;
                } else {
                    let mut ends = ends.into_iter().flatten();
                    firm = ends.any(|l| self.leans[l].gap < gap + 0.2 * thick);
                }
            }
            if firm {
                ends(r, w, &mut self.pushed);
                (r.load, r.rub) = (0., Vec3A::ZERO);
                continue;
            }
            (r.by, r.normal) = (by, normal);
            // What is too deep comes out slowly, and at a walk at most.
            let base = base - ((thick - gap).max(0.) * ease).min(max_push * h);
            let load = std::mem::take(&mut r.load) * kept;
            let off = base + normal.dot(go);
            if load == 0. && off > thick {
                continue;
            }
            let grip = (fabric_grip * s.grip).max(0.).sqrt();
            let rub = r.rub - normal * normal.dot(r.rub);
            self.touches.push(Touch {
                at: [ks[0], ks[1], ks[2], ks[0]],
                by: [by.x, by.y, by.z, 0.],
                normal,
                base,
                was,
                grip,
                body: r.body as usize,
                arm,
                load,
                rub: (rub * kept).clamp_length_max(grip * load),
                from: i as u32,
            });
        }
        let rests = &self.rests;
        self.leans.retain(|l| {
            let k = rests[l.from as usize].at[0] as usize;
            let go = w.go.get(k) - self.pushed.get(k);
            l.held > 0. || l.over + l.normal.dot(go - l.was) < 2. * thick
        });
        self.touches.len()
    }
    /// Solves these and those of layers with each other.
    fn press(&mut self, solids: &mut [Solid], bodies: usize, h: f32) {
        let w = &mut self.weave;
        with(Add(&self.start, &w.go, &mut self.place));
        self.near.look(&self.from, &self.place);
        self.near.touches(&self.start, &w.gone, &mut self.touches);
        if self.touches.is_empty() {
            self.pushed.fill(0.);
            return;
        }
        // Without the pushes of the last step.
        with(Without(&w.go, &mut self.pushed));
        w.go.clone_from(&self.pushed);
        for s in solids.iter_mut() {
            (s.slide, s.roll) = (Vec3A::ZERO, Vec3A::ZERO);
        }
        solve_with_rounds(
            &mut self.touches,
            &mut w.go,
            &w.light,
            solids,
            h,
            self.solver.contact_rounds,
            &mut self.gives,
        );
        with(Without(&w.go, &mut self.pushed));
        self.near.keep(&self.touches[bodies..]);
        for t in &self.touches[..bodies] {
            let r = &mut self.rests[t.from as usize];
            (r.load, r.rub) = (t.load, t.rub);
            let s = &mut solids[t.body];
            let push = -(t.normal * t.load + t.rub) * h;
            s.push += push;
            s.twist += t.arm.cross(push);
        }
        for s in solids {
            s.speed += s.slide / h;
            s.spin += s.roll / h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloth::{Fabric, Sheet};

    /// Something passes far away and is told before the ball that a cloth lies on. The cloth
    /// keeps its loads on the ball, and does not feel it.
    #[test]
    fn who_passes_does_not_take_the_loads_of_others() {
        let falls = |passes: bool| {
            let f = Fabric::canvas();
            let cut = Weave::new(Sheet::rectangle([13, 13], 0.1, &f), f);
            let mut cloth = Cloth::new(cut, |p| DVec3::new(p.x, 0.52, p.y));
            let ball = Solid::fixed(Form::Ball(0.5), DVec3::ZERO);
            let far = Solid::fixed(Form::None, DVec3::X * 50.);
            let mut push = vec![];
            for tick in 0..90 {
                let there = passes && (30..60).contains(&tick);
                match tick {
                    30 if passes => cloth.renumber(&[Some(1)]),
                    60 if passes => cloth.renumber(&[None, Some(0)]),
                    _ => {}
                }
                let all = if there { &[&far, &ball][..] } else { &[&ball] };
                let mut all: Vec<Solid> = all.iter().map(|s| (*s).clone()).collect();
                cloth.tick(1. / 60., 1. / 240., Vec3A::Y * -9.81, &mut all);
                push.push(all.last().unwrap().push);
            }
            (cloth.x, push)
        };
        assert!(falls(true) == falls(false));
    }
}
