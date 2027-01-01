//! Thin things that dangle: straps, laces, drawstrings, cords and tassels. A strand is
//! a chain of nodes with straight segments between them. It needs no world, only the
//! solids that it may touch.
//!
//! Each step of a strand is solved as a whole, as `weave.rs` does for its threads:
//! Newton's method on all of its segments and contacts at once, one block tridiagonal
//! system a round, with the sideways hold of what is taut and a check that no round
//! makes it worse. So it does not give like rubber however hard it is yanked. Bending
//! is soft, gets one look a step, and is implicit as in XPBD (Macklin and others
//! 2016). Air drags across a strand and rubs along it (Hoerner 1965).
//!
//! Strands weigh too little to move what they touch, and they do not meet each other.
//! After [`Strands::new`] and [`Strands::pin`] nothing here asks for memory.
use crate::cloth::params::StrandParams;
use crate::cloth::touch::{Form, Solid};
use glam::{DMat3, DQuat, DVec3, Quat, Vec3A};
use std::f32::consts::PI;
use std::ops::{Mul, Range, Sub};

/// Friction of air along the surface of a braided cord, by assumption, of the order
/// that Hoerner 1965 gives for turbulent flow.
const SKIN: f32 = 0.01;
/// Fastest that what is too deep in a body comes out, m/s.
const PUSH: f32 = 1.;
/// How often a step looks what touches and solves for it.
const LOOKS: usize = 3;
/// Rounds of Newton's method after a look, at most.
const TURNS: usize = 12;
/// A round that moves no node farther than this is the last, m.
const DONE: f64 = 1e-6;
/// How near a body has to be to be counted on in a solve, m.
const NEAR: f32 = 0.01;
/// How firm a body is in a solve, by what a node weighs and its segments hold. What
/// goes in by that is pushed out after. With 100 times that, a stomping body
/// stretched laces by a tenth and more; with 1 time, by a fiftieth.
const HARD: f64 = 1.;
/// How far a node slides before friction holds with all it has, m.
const STICKS: f64 = 1e-5;
/// Decay time constant for contact settling, s.
const CONTACT_CALM_TIME: f32 = 0.1;
/// Decay time constant for anchor-relative swing settling, s.
const SWING_CALM_TIME: f32 = 1.0;

/// What one strand is made of and how it is cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrandSpec {
    /// At least 2, and 3 for a closed one.
    pub nodes: usize,
    /// m from one node to the next.
    pub rest_len: f32,
    /// kg/m.
    pub mass_per_m: f32,
    /// Axial stiffness, N for a strain of 1.
    pub stretch: f32,
    /// Bending rigidity, N m². 0 for what has none.
    pub bend: f32,
    /// m, for contacts and for drag.
    pub radius: f32,
    /// Drag of a cylinder across the flow.
    pub drag: f32,
    /// Coulomb friction. What it makes with a solid is the geometric mean of both.
    pub grip: f32,
    /// Seconds: damping over stiffness, for stretch and for bending.
    pub loss: [f32; 2],
    /// The last node is followed by the first, as in a tied bow.
    pub closed: bool,
    /// Water absorbed at full soak, kg water per kg dry mass.
    pub water_hold: f32,
}
impl StrandSpec {
    /// Nylon webbing of 25 mm, `length` m long. Stiffness and radius by assumption:
    /// a radius between half its thickness and half its width.
    pub fn strap(nodes: usize, length: f32) -> Self {
        let p = StrandParams::default();
        Self {
            nodes,
            rest_len: length / nodes.saturating_sub(1).max(1) as f32,
            mass_per_m: p.strap_mass_per_m,
            stretch: p.strap_stretch,
            bend: p.strap_bend,
            radius: p.strap_radius,
            drag: p.strand_drag,
            grip: p.strand_grip,
            loss: [p.strand_stretch_loss, 0.01],
            closed: false,
            water_hold: p.strap_water_hold,
        }
    }
    /// Braided boot lace of 4 mm, cotton or polyester, `length` m long, all around for
    /// a closed one. Stiffness by assumption.
    pub fn lace(nodes: usize, length: f32, closed: bool) -> Self {
        let p = StrandParams::default();
        let links = if closed {
            nodes
        } else {
            nodes.saturating_sub(1)
        };
        Self {
            rest_len: length / links.max(1) as f32,
            mass_per_m: p.lace_mass_per_m,
            stretch: p.lace_stretch,
            bend: p.lace_bend,
            radius: p.lace_radius,
            closed,
            water_hold: p.lace_water_hold,
            ..Self::strap(nodes, length)
        }
    }
}

/// Holds a node to a place on a solid, exactly. The node does not touch that solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrandPin {
    pub strand: usize,
    pub node: usize,
    /// Which of the solids of [`Strands::tick`].
    pub solid: usize,
    /// From the middle of the solid, in its own axes.
    pub arm: Vec3A,
}

/// Internal pin binding a node to one solid or linearly blending two solids.
#[derive(Clone, Copy, Debug)]
struct PinEntry {
    solid_a: usize,
    arm_a: Vec3A,
    /// Optional second solid, its local arm, and blend weight in `[0, 1]`.
    blend: Option<(usize, Vec3A, f32)>,
}

/// Where a node was in a solid in this step.
#[derive(Clone, Copy, Debug)]
struct Contact {
    solid: usize,
    normal: Vec3A,
    /// How far it was in, m.
    depth: f32,
}
/// What friction does to a node in a solve.
#[derive(Clone, Copy, Debug)]
struct Rub {
    /// Coulomb friction times h², kg m, across this.
    force: f64,
    normal: DVec3,
    /// Where the node would be had it stuck to the solid since the step began.
    from: DVec3,
}
impl Rub {
    /// How far a node at `x` has slid, and that rounded off where it is small.
    fn slid(&self, x: DVec3) -> (DVec3, f64) {
        let way = x - self.from;
        let way = way - self.normal * self.normal.dot(way);
        (way, (way.length_squared() + STICKS * STICKS).sqrt())
    }
}

/// The side of a body that a node or a place on a segment has to stay on.
#[derive(Clone, Copy, Debug)]
struct Plane {
    solid: usize,
    normal: DVec3,
    /// A place on it.
    at: DVec3,
    /// Of the second node of a segment.
    share: f64,
    /// How deep it was when found, m.
    deep: f32,
}
impl Plane {
    /// How far `x` is on the wrong side.
    fn under(&self, x: DVec3) -> f64 {
        self.normal.dot(self.at - x)
    }
}

#[derive(Clone, Debug)]
struct Strand {
    spec: StrandSpec,
    nodes: Range<usize>,
}

/// The equations of one strand for a round, by node: what holds a node, what joins it
/// to the next one, how it is pushed, and room to work in.
#[derive(Clone, Debug)]
struct System {
    diag: Vec<DMat3>,
    off: Vec<DMat3>,
    right: Vec<DVec3>,
    over: Vec<DMat3>,
    inverse: Vec<DMat3>,
    ring: Vec<DMat3>,
    /// Where nodes were before the round.
    old: Vec<DVec3>,
}

/// Any number of strands, their nodes one after another.
#[derive(Clone, Debug)]
pub struct Strands {
    all: Vec<Strand>,
    pins: Vec<PinEntry>,
    /// Places, m, and speeds, m/s.
    x: Vec<DVec3>,
    v: Vec<Vec3A>,
    /// 1/kg dry inverse mass, never zeroed by pins.
    dry_light: Vec<f32>,
    /// 1/kg effective inverse mass. 0 for what is pinned.
    light: Vec<f32>,
    /// Per-node wetness in `[0, 1]`. 0 is dry, 1 is saturated.
    wet: Vec<f32>,
    /// Which pin holds a node.
    held: Vec<Option<usize>>,
    /// Scratch of a step: where it began, where inertia takes each node, contacts,
    /// and what a solve counts on, for each node and for each segment.
    before: Vec<DVec3>,
    aim: Vec<DVec3>,
    touch: Vec<Option<Contact>>,
    at_node: Vec<Option<Plane>>,
    at_link: Vec<Option<Plane>>,
    rub: Vec<Option<Rub>>,
    system: System,
    /// Incremented whenever positions or wetness change.
    revision: u64,
}

impl Strands {
    /// Strands as `specs` tell, at rest, node `k` of strand `s` at `init(s, k)`.
    ///
    /// # Panics
    /// If a spec has too few nodes, no length or no mass.
    pub fn new(specs: &[StrandSpec], init: impl Fn(usize, usize) -> DVec3) -> Self {
        let (mut all, mut x, mut light) = (vec![], vec![], vec![]);
        for (s, spec) in specs.iter().enumerate() {
            let least = if spec.closed { 3 } else { 2 };
            assert!(
                spec.nodes >= least && spec.rest_len > 0. && spec.mass_per_m > 0.,
                "a strand of {spec:?}"
            );
            let first = x.len();
            for k in 0..spec.nodes {
                x.push(init(s, k));
                // An end of an open one stands for half a segment.
                let half = !spec.closed && (k == 0 || k + 1 == spec.nodes);
                let long = if half { 0.5 } else { 1. } * spec.rest_len;
                light.push(1. / (spec.mass_per_m * long));
            }
            all.push(Strand {
                spec: *spec,
                nodes: first..x.len(),
            });
        }
        let n = x.len();
        let zeros = || vec![DMat3::ZERO; n];
        Self {
            all,
            pins: vec![],
            v: vec![Vec3A::ZERO; n],
            dry_light: light.clone(),
            light,
            wet: vec![0.; n],
            held: vec![None; n],
            before: x.clone(),
            aim: x.clone(),
            x,
            touch: vec![None; n],
            at_node: vec![None; n],
            at_link: vec![None; n],
            rub: vec![None; n],
            system: System {
                diag: zeros(),
                off: zeros(),
                right: vec![DVec3::ZERO; n],
                over: zeros(),
                inverse: zeros(),
                ring: zeros(),
                old: vec![DVec3::ZERO; n],
            },
            revision: 0,
        }
    }
    /// How many strands there are.
    pub fn count(&self) -> usize {
        self.all.len()
    }
    /// Monotonic counter incremented when strand positions or wetness change.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Per-node wetness in `[0, 1]` for `strand`.
    pub fn wetness(&self, strand: usize) -> &[f32] {
        &self.wet[self.all[strand].nodes.clone()]
    }
    /// Sets wetness in `[0, 1]` for one node, updating its effective mass.
    ///
    /// # Panics
    /// If there is no such node.
    pub fn set_wet(&mut self, strand: usize, node: usize, wet: f32) {
        let nodes = &self.all[strand].nodes;
        assert!(node < nodes.len(), "no node {node} to wet");
        let w = clamp_unit(wet);
        let k = nodes.start + node;
        self.wet[k] = w;
        if self.held[k].is_none() {
            let hold = self.all[strand].spec.water_hold.max(0.);
            self.light[k] = self.dry_light[k] / (1. + hold * w);
        }
        self.revision = self.revision.wrapping_add(1);
    }
    /// Sets wetness in `[0, 1]` uniformly for all nodes of `strand`.
    pub fn soak(&mut self, strand: usize, wet: f32) {
        let w = clamp_unit(wet);
        let nodes = self.all[strand].nodes.clone();
        let hold = self.all[strand].spec.water_hold.max(0.);
        let inv_scale = 1. / (1. + hold * w);
        for k in nodes {
            self.wet[k] = w;
            if self.held[k].is_none() {
                self.light[k] = self.dry_light[k] * inv_scale;
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }
    /// Holds a node to a solid from now on, in place of what held it before.
    ///
    /// # Panics
    /// If there is no such node.
    pub fn pin(&mut self, pin: StrandPin) {
        self.set_pin(
            pin.strand,
            pin.node,
            PinEntry {
                solid_a: pin.solid,
                arm_a: pin.arm,
                blend: None,
            },
        );
    }
    /// Holds a node to a linear blend between two solids `a` and `b` at their local
    /// arms, with `weight_b` clamped to `[0, 1]`.
    ///
    /// # Panics
    /// If there is no such node.
    pub fn pin_blended(
        &mut self,
        strand: usize,
        node: usize,
        a: (usize, Vec3A),
        b: (usize, Vec3A),
        weight_b: f32,
    ) {
        self.set_pin(
            strand,
            node,
            PinEntry {
                solid_a: a.0,
                arm_a: a.1,
                blend: Some((b.0, b.1, clamp_unit(weight_b))),
            },
        );
    }
    fn set_pin(&mut self, strand: usize, node: usize, entry: PinEntry) {
        let nodes = &self.all[strand].nodes;
        assert!(node < nodes.len(), "no node {node} to pin");
        let k = nodes.start + node;
        match self.held[k] {
            Some(at) => self.pins[at] = entry,
            None => {
                self.held[k] = Some(self.pins.len());
                self.pins.push(entry);
            }
        }
        self.light[k] = 0.;
    }
    /// `dt` seconds in steps of at most `most`, with gravity `g` in air of
    /// `air_density` kg/m³ that goes at `wind`, among `solids`. These are told as
    /// they are when the tick begins and are moved along by their speed and spin, as
    /// [`Rig::advance`](crate::cloth::rig::Rig::advance) gives them.
    ///
    /// # Panics
    /// If a pin holds to a solid that is not there.
    pub fn tick(
        &mut self,
        dt: f32,
        most: f32,
        g: Vec3A,
        wind: Vec3A,
        air_density: f32,
        solids: &mut [Solid],
    ) {
        if !(dt > 0. && dt.is_finite()) {
            return;
        }
        let params = StrandParams::default();
        let most = if most > 0. {
            most
        } else {
            params.strand_max_step
        };
        // What is longer by a rounding is not longer.
        let steps = (dt / most * params.step_slack).ceil().max(1.) as usize;
        let h = dt / steps as f32;
        for s in solids.iter_mut() {
            (s.gone, s.turned) = (Vec3A::ZERO, Quat::IDENTITY);
        }
        let air = (wind, air_density.max(0.));
        for _ in 0..steps {
            solids.iter_mut().for_each(|s| s.go(h));
            for s in 0..self.all.len() {
                let Strand { spec, ref nodes } = self.all[s];
                let nodes = nodes.clone();
                self.predict(&spec, nodes.clone(), h, g, air);
                self.hold(nodes.clone(), solids);
                self.bend(&spec, nodes.clone(), h);
                self.aim[nodes.clone()].copy_from_slice(&self.x[nodes.clone()]);
                self.touch[nodes.clone()].fill(None);
                for round in 0..LOOKS {
                    self.look(&spec, nodes.clone(), solids);
                    self.grip(&spec, nodes.clone(), solids, h, round == 0);
                    self.solve(&spec, nodes.clone(), h);
                }
                self.clear(&spec, nodes.clone(), solids);
                self.settle(nodes, solids, h);
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }
    /// Where the nodes of a strand are.
    pub fn positions(&self, strand: usize) -> &[DVec3] {
        &self.x[self.all[strand].nodes.clone()]
    }
    /// The way a strand goes at each of its nodes, into `out`.
    pub fn tangents(&self, strand: usize, out: &mut Vec<Vec3A>) {
        let Strand { spec, nodes } = &self.all[strand];
        let x = &self.x[nodes.clone()];
        out.clear();
        out.extend((0..x.len()).map(|k| tangent(x, k, spec.closed)));
    }
    /// By which part of its length the segment that is furthest off is too long or
    /// too short.
    pub fn strain(&self, strand: usize) -> f64 {
        let Strand { spec, nodes } = &self.all[strand];
        let x = &self.x[nodes.clone()];
        let rest = f64::from(spec.rest_len);
        (0..links(spec))
            .map(|i| (x[(i + 1) % x.len()].distance(x[i]) / rest - 1.).abs())
            .fold(0., f64::max)
    }
    /// The same strands with their places told from somewhere else. Solids have to
    /// be told from there as well.
    pub fn rebase(&mut self, by: DVec3) {
        self.x.iter_mut().for_each(|x| *x += by);
        self.revision = self.revision.wrapping_add(1);
    }
    /// Turns all strands by `delta_rot` about `pivot` and then moves them by
    /// `delta_pos`, speeds and all. For an owner that is put somewhere else, whose
    /// solids get there by [`Rig::snap`](crate::cloth::rig::Rig::snap).
    pub fn transform(&mut self, delta_pos: DVec3, delta_rot: DQuat, pivot: DVec3) {
        for x in &mut self.x {
            *x = pivot + delta_rot * (*x - pivot) + delta_pos;
        }
        let turn = delta_rot.as_quat();
        self.v.iter_mut().for_each(|v| *v = turn * *v);
        self.revision = self.revision.wrapping_add(1);
    }
    /// Stops all that moves.
    pub fn reset_motion(&mut self) {
        self.v.fill(Vec3A::ZERO);
    }
    /// Replaces node positions of `strand` in place, zeroing their velocities while preserving
    /// per-node wetness, pins and revision continuity.
    ///
    /// # Panics
    /// If `strand` does not exist or `pts.len()` does not match its node count.
    pub fn set_positions(&mut self, strand: usize, pts: &[DVec3]) {
        let nodes = self.all[strand].nodes.clone();
        assert_eq!(
            pts.len(),
            nodes.len(),
            "strand {strand} expects {} points, got {}",
            nodes.len(),
            pts.len()
        );
        self.x[nodes.clone()].copy_from_slice(pts);
        self.before[nodes.clone()].copy_from_slice(pts);
        self.aim[nodes.clone()].copy_from_slice(pts);
        self.v[nodes].fill(Vec3A::ZERO);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Where nodes would get with what they have, gravity and air.
    fn predict(
        &mut self,
        spec: &StrandSpec,
        nodes: Range<usize>,
        h: f32,
        g: Vec3A,
        (wind, density): (Vec3A, f32),
    ) {
        self.before[nodes.clone()].copy_from_slice(&self.x[nodes.clone()]);
        // 1/m: how much of the speed against the air goes, for each m/s of it.
        let across = density * spec.drag * spec.radius / spec.mass_per_m;
        let along = density * SKIN * PI * spec.radius / spec.mass_per_m;
        for k in nodes.clone() {
            if self.light[k] == 0. {
                continue;
            }
            // Wet nodes carry added water mass, reducing drag acceleration proportionally.
            let wet_scale = self.light[k] / self.dry_light[k];
            let way = tangent(&self.before[nodes.clone()], k - nodes.start, spec.closed);
            let off = self.v[k] + g * h - wind;
            let slides = way * way.dot(off);
            let crosses = off - slides;
            // Towards the speed of the air, and never past it.
            self.v[k] = wind
                + crosses / (1. + across * wet_scale * crosses.length() * h)
                + slides / (1. + along * wet_scale * slides.length() * h);
            self.x[k] += (self.v[k] * h).as_dvec3();
        }
    }
    /// Puts what is pinned where its solid has got to.
    fn hold(&mut self, nodes: Range<usize>, solids: &[Solid]) {
        for k in nodes {
            let Some(pin) = self.held[k].map(|p| self.pins[p]) else {
                continue;
            };
            let (mid_a, turn_a) = now(&solids[pin.solid_a]);
            let pa = mid_a + (turn_a * pin.arm_a).as_dvec3();
            self.x[k] = match pin.blend {
                Some((solid_b, arm_b, w)) => {
                    let (mid_b, turn_b) = now(&solids[solid_b]);
                    let pb = mid_b + (turn_b * arm_b).as_dvec3();
                    let w = f64::from(w);
                    pa * (1. - w) + pb * w
                }
                None => pa,
            };
        }
    }
    /// Each node goes towards the line between its neighbours, with implicit internal
    /// bend damping (`spec.loss[1]`) and wetness softening for absorbent fibers.
    fn bend(&mut self, spec: &StrandSpec, nodes: Range<usize>, h: f32) {
        let n = nodes.len();
        if spec.bend <= 0. || n < 3 {
            return;
        }
        let sp = StrandParams::default();
        let long = spec.rest_len;
        let long3_over_h2 = long * long * long / (h * h);
        let lossy = spec.loss[1].max(0.) / h;
        let softens = spec.water_hold > sp.strand_wet_threshold;
        let count = if spec.closed { n } else { n - 2 };
        for rev in [false, true] {
            for idx in 0..count {
                let i = if rev { count - 1 - idx } else { idx };
                // Before, at and after the node in the middle.
                let [a, b, c] = [0, 1, 2].map(|o| nodes.start + (i + o) % n);
                let [wa, wb, wc] = [a, b, c].map(|k| self.light[k]);
                let give = wa + 2. * (2. * wb) + wc;
                if give == 0. {
                    continue;
                }
                let bend = if softens {
                    spec.bend * (1. - sp.strand_wet_soften * self.wet[b])
                } else {
                    spec.bend
                };
                // Two symmetric half-sweeps keep total stiffness without alternating chatter.
                let soft = 2. * long3_over_h2 / bend;
                let bent = (self.x[a] - self.x[b]).as_vec3a() + (self.x[c] - self.x[b]).as_vec3a();
                let went = |k: usize| (self.x[k] - self.before[k]).as_vec3a();
                let quick = went(a) - went(b) * 2. + went(c);
                let push = -(bent + quick * lossy) / ((1. + lossy) * give + soft);
                self.x[a] += (push * wa).as_dvec3();
                self.x[b] -= (push * (2. * wb)).as_dvec3();
                self.x[c] += (push * wc).as_dvec3();
            }
        }
    }
    /// Finds what of a strand is in a solid or near it: the deepest for each node and
    /// each segment.
    fn look(&mut self, spec: &StrandSpec, nodes: Range<usize>, solids: &[Solid]) {
        self.at_node[nodes.clone()].fill(None);
        self.at_link[nodes.clone()].fill(None);
        let first = nodes.start;
        each_contact(
            spec,
            nodes,
            solids,
            (&self.light, &self.held, &self.pins),
            &mut self.x,
            NEAR,
            |_, what, plane| {
                let found = match what {
                    What::Node(k) => &mut self.at_node[k],
                    What::Link(i) => &mut self.at_link[first + i],
                };
                if found.is_none_or(|f| f.deep < plane.deep) {
                    *found = Some(plane);
                }
            },
        );
    }
    /// Takes each node to where inertia, the segments and what it leans on agree, by
    /// Newton's method. A step of `h` seconds.
    fn solve(&mut self, spec: &StrandSpec, nodes: Range<usize>, h: f32) {
        let n = nodes.len();
        let first = nodes.start;
        let h2 = f64::from(h) * f64::from(h);
        // kg: what each holds for each m that it is off, times h².
        let stiff = f64::from(spec.stretch.max(0.)) / f64::from(spec.rest_len) * h2;
        let link = Link {
            rest: f64::from(spec.rest_len),
            stiff,
            lossy: stiff * f64::from(spec.loss[0].max(0.) / h),
            count: links(spec),
        };
        let hard = HARD * (f64::from(spec.mass_per_m * spec.rest_len) + 2. * stiff);
        for _ in 0..TURNS {
            let before = self.assemble(nodes.clone(), &link, hard);
            let ring = spec.closed.then(|| {
                let [a, b] = [first + n - 1, first];
                let (_, hold) = self.link(&link, a, b);
                (hold, [b, a].map(|k| self.free(k)))
            });
            let s = &mut self.system;
            solve_blocks(
                &s.diag[..n],
                &s.off[..n],
                [&mut s.inverse[..n], &mut s.over[..n], &mut s.ring[..n]],
                ring,
                &mut s.right[..n],
            );
            s.old[..n].copy_from_slice(&self.x[nodes.clone()]);
            let far = s.right[..n].iter().map(|d| d.length()).fold(0., f64::max);
            // The way is right and may be too long.
            let mut part = 1.;
            loop {
                for i in 0..n {
                    self.x[first + i] = self.system.old[i] + self.system.right[i] * part;
                }
                let backtrack_min = StrandParams::default().strand_backtrack_min;
                if part < backtrack_min || self.energy(nodes.clone(), &link, hard) <= before {
                    break;
                }
                part *= 0.5;
            }
            if far * part < DONE {
                break;
            }
        }
    }
    /// 1 where a node moves, 0 where it is pinned.
    fn free(&self, k: usize) -> f64 {
        if self.light[k] > 0. { 1. } else { 0. }
    }
    /// The force of the segment from `a` to `b` on `b`, turned around, and how it
    /// holds: along it, and sideways where it is taut.
    fn link(&self, link: &Link, a: usize, b: usize) -> (DVec3, DMat3) {
        let d = self.x[b] - self.x[a];
        let len = d.length();
        let way = if len > 1e-9 { d / len } else { DVec3::Y };
        let was = self.before[b].distance(self.before[a]);
        let pull = link.stiff * (len - link.rest) + link.lossy * (len - was);
        let side = pull.max(0.) / len.max(0.1 * link.rest);
        let along = link.stiff + link.lossy - side;
        let hold = DMat3::from_diagonal(DVec3::splat(side)) + outer(way) * along;
        (way * pull, hold)
    }
    /// Writes the equations of a round into `system`. The answer is what
    /// [`Strands::energy`] is now.
    fn assemble(&mut self, nodes: Range<usize>, link: &Link, hard: f64) -> f64 {
        let (n, first) = (nodes.len(), nodes.start);
        for i in 0..n {
            let k = first + i;
            let weighs = if self.light[k] > 0. {
                1. / f64::from(self.light[k])
            } else {
                0.
            };
            self.system.diag[i] = DMat3::from_diagonal(DVec3::splat(weighs));
            self.system.off[i] = DMat3::ZERO;
            self.system.right[i] = (self.aim[k] - self.x[k]) * weighs;
            if let Some(p) = self.at_node[k] {
                let under = p.under(self.x[k]);
                if under > 0. {
                    self.system.diag[i] += outer(p.normal) * hard;
                    self.system.right[i] += p.normal * (hard * under);
                }
            }
            if let Some(r) = self.rub[k] {
                let (way, far) = r.slid(self.x[k]);
                let holds = r.force / far;
                self.system.diag[i] += (DMat3::IDENTITY - outer(r.normal)) * holds;
                self.system.right[i] -= way * holds;
            }
        }
        for i in 0..link.count {
            let j = (i + 1) % n;
            let (a, b) = (first + i, first + j);
            let (pull, hold) = self.link(link, a, b);
            let s = &mut self.system;
            s.right[i] += pull;
            s.right[j] -= pull;
            // The one that closes a ring holds through `ring`.
            if j > i {
                s.diag[i] += hold;
                s.diag[j] += hold;
                s.off[i] -= hold;
            }
            if let Some(p) = self.at_link[a] {
                let under = p.under(self.x[a].lerp(self.x[b], p.share));
                if under > 0. {
                    let by = [1. - p.share, p.share];
                    let wall = outer(p.normal) * hard;
                    s.right[i] += p.normal * (hard * under * by[0]);
                    s.right[j] += p.normal * (hard * under * by[1]);
                    s.diag[i] += wall * (by[0] * by[0]);
                    s.diag[j] += wall * (by[1] * by[1]);
                    if j > i {
                        s.off[i] += wall * (by[0] * by[1]);
                    }
                }
            }
        }
        // What is pinned stays.
        for i in 0..n {
            if self.light[first + i] > 0. {
                continue;
            }
            let s = &mut self.system;
            (s.diag[i], s.right[i], s.off[i]) = (DMat3::IDENTITY, DVec3::ZERO, DMat3::ZERO);
            if i > 0 {
                s.off[i - 1] = DMat3::ZERO;
            }
        }
        self.energy(nodes, link, hard)
    }
    /// What the segments and bodies store and the way from where inertia takes the
    /// nodes, times h².
    fn energy(&self, nodes: Range<usize>, link: &Link, hard: f64) -> f64 {
        let (n, first) = (nodes.len(), nodes.start);
        let square = |x: f64| 0.5 * x * x;
        let mut sum = 0.;
        for k in nodes {
            if self.light[k] > 0. {
                sum += 0.5 * self.x[k].distance_squared(self.aim[k]) / f64::from(self.light[k]);
            }
            if let Some(p) = self.at_node[k] {
                sum += hard * square(p.under(self.x[k]).max(0.));
            }
            if let Some(r) = self.rub[k] {
                sum += r.force * (r.slid(self.x[k]).1 - STICKS);
            }
        }
        for i in 0..link.count {
            let (a, b) = (first + i, first + (i + 1) % n);
            let len = self.x[a].distance(self.x[b]);
            let was = self.before[a].distance(self.before[b]);
            sum += link.stiff * square(len - link.rest) + link.lossy * square(len - was);
            if let Some(p) = self.at_link[a] {
                let under = p.under(self.x[a].lerp(self.x[b], p.share));
                sum += hard * square(under.max(0.));
            }
        }
        sum
    }
    /// What friction each node gets in the next solve, from how hard it is pressed: at
    /// first by how far inertia takes it in, then by how hard the last solve held it.
    fn grip(
        &mut self,
        spec: &StrandSpec,
        nodes: Range<usize>,
        solids: &[Solid],
        h: f32,
        first_look: bool,
    ) {
        let (n, first) = (nodes.len(), nodes.start);
        let h2 = f64::from(h) * f64::from(h);
        let stiff = f64::from(spec.stretch.max(0.)) / f64::from(spec.rest_len) * h2;
        let hard = HARD * (f64::from(spec.mass_per_m * spec.rest_len) + 2. * stiff);
        self.rub[nodes.clone()].fill(None);
        let mut press = |k: usize, p: Plane, under: f64, share: f64| {
            if self.light[k] == 0. || share <= 0. {
                return;
            }
            let weighs = 1. / f64::from(self.light[k]);
            // kg m: the push of the body times h².
            let push = if first_look {
                weighs * f64::from(p.deep.max(0.))
            } else {
                hard * under.max(0.)
            } * share;
            if push <= 0. {
                return;
            }
            let s = &solids[p.solid];
            if first_look {
                let depth = (push / weighs) as f32;
                add(&mut self.touch[k], p.solid, p.normal.as_vec3a(), depth);
            }
            let arm = (self.x[k] - now(s).0).as_vec3a();
            let grip = f64::from((spec.grip * s.grip).max(0.).sqrt());
            let so_far = self.rub[k].map_or(0., |r| r.force);
            self.rub[k] = Some(Rub {
                force: so_far + grip * push,
                normal: p.normal,
                from: self.before[k] + s.goes(arm, h).as_dvec3(),
            });
        };
        for k in nodes.clone() {
            if let Some(p) = self.at_node[k] {
                press(k, p, p.under(self.x[k]), 1.);
            }
        }
        for i in 0..links(spec) {
            let [a, b] = [first + i, first + (i + 1) % n];
            if let Some(p) = self.at_link[a] {
                let under = p.under(self.x[a].lerp(self.x[b], p.share));
                press(a, p, under, 1. - p.share);
                press(b, p, under, p.share);
            }
        }
    }
    /// Pushes what of a strand is still in a solid out of it.
    fn clear(&mut self, spec: &StrandSpec, nodes: Range<usize>, solids: &[Solid]) {
        let (n, first) = (nodes.len(), nodes.start);
        let light = &self.light;
        let touch = &mut self.touch;
        each_contact(
            spec,
            nodes,
            solids,
            (light, &self.held, &self.pins),
            &mut self.x,
            0.,
            |x, what, p| {
                let (ends, by) = match what {
                    What::Node(k) => ([k, k], [1., 0.]),
                    What::Link(i) => ([first + i, first + (i + 1) % n], [1. - p.share, p.share]),
                };
                let give: f64 = (0..2)
                    .map(|e| by[e] * by[e] * f64::from(light[ends[e]]))
                    .sum();
                if give <= 0. {
                    return;
                }
                for (k, by) in ends.into_iter().zip(by) {
                    let moves = by * f64::from(light[k]) * f64::from(p.deep) / give;
                    if moves > 0. {
                        x[k] += p.normal * moves;
                        add(&mut touch[k], p.solid, p.normal.as_vec3a(), moves as f32);
                    }
                }
            },
        );
    }
    /// The speeds after a step, with Galilean-invariant contact and swing settling.
    fn settle(&mut self, nodes: Range<usize>, solids: &[Solid], h: f32) {
        let mut pin_vel_sum = Vec3A::ZERO;
        let mut pin_count = 0u32;
        for k in nodes.clone() {
            self.v[k] = (self.x[k] - self.before[k]).as_vec3a() / h;
            if self.held[k].is_some() {
                pin_vel_sum += self.v[k];
                pin_count += 1;
            }
        }
        let anchor_vel = (pin_count > 0).then(|| pin_vel_sum / pin_count as f32);
        let sp = StrandParams::default();
        let contact_calm2 = sp.contact_calm_speed * sp.contact_calm_speed;
        let swing_calm2 = sp.swing_calm_speed * sp.swing_calm_speed;
        for k in nodes {
            if self.light[k] == 0. {
                continue;
            }
            if let Some(c) = self.touch[k] {
                let s = &solids[c.solid];
                let other = s.speed + s.spin.cross((self.x[k] - now(s).0).as_vec3a());
                // What was deep in a body was not thrown out of it.
                let deep = c.depth > (PUSH + c.normal.dot(other).max(0.)) * h;
                let off = c.normal.dot(self.v[k] - other);
                if deep && off > PUSH {
                    self.v[k] -= c.normal * (off - PUSH);
                }
                let rel = self.v[k] - other;
                let rel2 = rel.length_squared();
                if rel2 < contact_calm2 {
                    let damp = (h / CONTACT_CALM_TIME) * (1. - rel2 / contact_calm2);
                    self.v[k] = other + rel / (1. + damp);
                }
            } else if let Some(base) = anchor_vel {
                let rel = self.v[k] - base;
                let rel2 = rel.length_squared();
                if rel2 < swing_calm2 {
                    let damp = (h / SWING_CALM_TIME) * (1. - rel2 / swing_calm2);
                    self.v[k] = base + rel / (1. + damp);
                }
            }
        }
    }
}

/// A node was in a solid by `depth` more.
fn add(touch: &mut Option<Contact>, solid: usize, normal: Vec3A, depth: f32) {
    let depth = depth + touch.map_or(0., |c| c.depth);
    *touch = Some(Contact {
        solid,
        normal,
        depth,
    });
}
/// The segments of one strand in a step, all alike.
struct Link {
    rest: f64,
    /// N/m times h², kg, and that of damping.
    stiff: f64,
    lossy: f64,
    count: usize,
}
/// What of a strand meets a solid.
#[derive(Clone, Copy)]
enum What {
    /// Of all nodes.
    Node(usize),
    /// Of the segments of its strand.
    Link(usize),
}
/// Calls `found` for each node and then each segment of a strand that is in a solid
/// or nearer to it than `near`, with the side of the body it has to stay on. What
/// `found` moves counts for what is asked after it.
fn each_contact(
    spec: &StrandSpec,
    nodes: Range<usize>,
    solids: &[Solid],
    (light, held, pins): (&[f32], &[Option<usize>], &[PinEntry]),
    x: &mut [DVec3],
    near: f32,
    mut found: impl FnMut(&mut [DVec3], What, Plane),
) {
    let (n, first) = (nodes.len(), nodes.start);
    let radius = spec.radius.max(1e-5);
    for (which, s) in solids.iter().enumerate() {
        if matches!(s.form, Form::None) {
            continue;
        }
        let (mid, turn) = now(s);
        let back = turn.inverse();
        let reach = s.form.reach() + radius + near;
        // Edges are round as far as the strand is thick, and never more than a box
        // or a cylinder has room for.
        let round = match s.form {
            Form::Box(half) => radius.min(0.5 * half.min_element()),
            Form::Cylinder(r, half) => radius.min(0.5 * r.min(half)),
            _ => radius,
        };
        let parent = |k: usize| {
            held[k].is_some_and(|p| {
                let pin = pins[p];
                match pin.blend {
                    Some((solid_b, _, w)) => {
                        (pin.solid_a == which && w < 1.) || (solid_b == which && w > 0.)
                    }
                    None => pin.solid_a == which,
                }
            })
        };
        for k in nodes.clone() {
            let p = (x[k] - mid).as_vec3a();
            if light[k] == 0. || p.length() > reach {
                continue;
            }
            let (gap, normal) = s.form.gap(back * p, round);
            let deep = radius - gap;
            if deep > -near {
                let normal = (turn * normal).as_dvec3();
                let plane = Plane {
                    solid: which,
                    normal,
                    at: x[k] + normal * f64::from(deep),
                    share: 0.,
                    deep,
                };
                found(x, What::Node(k), plane);
            }
        }
        for i in 0..links(spec) {
            let [a, b] = [first + i, first + (i + 1) % n];
            if parent(a) || parent(b) {
                continue;
            }
            let ends = [a, b].map(|k| (x[k] - mid).as_vec3a());
            if (0.5 * (ends[0] + ends[1])).length() > reach + spec.rest_len {
                continue;
            }
            let Some((share, gap, normal)) = s.form.over(ends.map(|p| back * p), round) else {
                continue;
            };
            let deep = radius - gap;
            if deep > -near {
                let normal = (turn * normal).as_dvec3();
                let share = f64::from(share);
                let plane = Plane {
                    solid: which,
                    normal,
                    at: x[a].lerp(x[b], share) + normal * f64::from(deep),
                    share,
                    deep,
                };
                found(x, What::Link(i), plane);
            }
        }
    }
}

/// Clamps a scalar to `[0, 1]`, mapping NaN to `0`.
fn clamp_unit(v: f32) -> f32 {
    if v.is_nan() { 0. } else { v.clamp(0., 1.) }
}
/// How many segments it has.
fn links(spec: &StrandSpec) -> usize {
    if spec.closed {
        spec.nodes
    } else {
        spec.nodes - 1
    }
}
/// The way from the node before `k` to the one after it.
fn tangent(x: &[DVec3], k: usize, closed: bool) -> Vec3A {
    let n = x.len();
    let (a, b) = if closed {
        ((k + n - 1) % n, (k + 1) % n)
    } else {
        (k.saturating_sub(1), (k + 1).min(n - 1))
    };
    (x[b] - x[a]).as_vec3a().try_normalize().unwrap_or(Vec3A::Y)
}
/// Where a solid is now and how it is turned.
fn now(s: &Solid) -> (DVec3, Quat) {
    (s.at + s.gone.as_dvec3(), s.turned * s.turn.as_quat())
}
/// Column times row: what holds only along `n`.
fn outer(n: DVec3) -> DMat3 {
    DMat3::from_cols(n * n.x, n * n.y, n * n.z)
}
/// Solves a symmetric block tridiagonal system, `off[i]` joining rows `i` and `i + 1`,
/// and leaves the answer in `right`. With a `ring`, the last row and the first are
/// joined as well, by what `hold` adds to each of them where its `free` is 1 and takes
/// from what is between them (Woodbury 1950). `room` is to work in.
fn solve_blocks(
    diag: &[DMat3],
    off: &[DMat3],
    [inverse, over, ring]: [&mut [DMat3]; 3],
    joined: Option<(DMat3, [f64; 2])>,
    right: &mut [DVec3],
) {
    let m = diag.len();
    for i in 0..m {
        let mut own = diag[i];
        if i > 0 {
            own -= off[i - 1].transpose() * over[i - 1];
        }
        inverse[i] = own.inverse();
        over[i] = inverse[i] * off[i];
    }
    substitute(off, inverse, over, right);
    let Some((hold, [first, last])) = joined else {
        return;
    };
    ring.fill(DMat3::ZERO);
    ring[0] = DMat3::IDENTITY * first;
    ring[m - 1] = DMat3::IDENTITY * -last;
    substitute(off, inverse, over, ring);
    let felt = right[0] * first - right[m - 1] * last;
    let own = ring[0] * first - ring[m - 1] * last;
    let take = hold * ((DMat3::IDENTITY + own * hold).inverse() * felt);
    for (right, ring) in right.iter_mut().zip(ring) {
        *right -= *ring * take;
    }
}
/// The second half of the above, for one right side after the other.
fn substitute<T: Copy + Sub<Output = T>>(
    off: &[DMat3],
    inverse: &[DMat3],
    over: &[DMat3],
    right: &mut [T],
) where
    DMat3: Mul<T, Output = T>,
{
    let m = right.len();
    right[0] = inverse[0] * right[0];
    for i in 1..m {
        right[i] = inverse[i] * (right[i] - off[i - 1].transpose() * right[i - 1]);
    }
    for i in (0..m - 1).rev() {
        right[i] = right[i] - over[i] * right[i + 1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloth::rig::{Bone, Frame, Rig};

    const MOST: f32 = 1. / 240.;
    const G: Vec3A = Vec3A::new(0., -9.81, 0.);
    const AIR: f32 = 1.2;

    fn post() -> [Solid; 1] {
        [Solid::fixed(Form::None, DVec3::ZERO)]
    }
    fn pin(strand: usize, node: usize, solid: usize, arm: Vec3A) -> StrandPin {
        StrandPin {
            strand,
            node,
            solid,
            arm,
        }
    }
    fn run(all: &mut Strands, seconds: f32, wind: Vec3A, solids: &mut [Solid]) {
        for _ in 0..(seconds * 60.) as usize {
            all.tick(1. / 60., MOST, G, wind, AIR, solids);
        }
    }
    fn fastest(all: &Strands) -> f32 {
        all.v.iter().map(|v| v.length()).fold(0., f32::max)
    }
    /// A strap that starts level and a lace tied to a loop, both held by their first
    /// node at the origin.
    fn hung() -> Strands {
        let specs = [StrandSpec::strap(13, 0.48), StrandSpec::lace(24, 0.6, true)];
        let mut all = Strands::new(&specs, |s, k| {
            if s == 0 {
                return DVec3::X * (k as f64 * 0.04);
            }
            let a = std::f64::consts::TAU * k as f64 / 24.;
            let r = 0.6 / std::f64::consts::TAU;
            DVec3::new(r * a.sin(), r * (a.cos() - 1.), 0.)
        });
        all.pin(pin(0, 0, 0, Vec3A::ZERO));
        all.pin(pin(1, 0, 0, Vec3A::ZERO));
        all
    }

    #[test]
    fn what_hangs_comes_to_rest_below_its_pin() {
        let mut all = hung();
        let mut solids = post();
        for tick in 0..1800 {
            all.tick(1. / 60., MOST, G, Vec3A::ZERO, AIR, &mut solids);
            for s in 0..2 {
                assert!(all.strain(s) < 0.02, "{tick}: {s} {}", all.strain(s));
            }
        }
        let end = all.positions(0)[12];
        assert!(end.y < -0.47 && end.x.abs() < 0.08, "{end}");
        let low = all.positions(1).iter().map(|x| x.y).fold(0., f64::min);
        assert!(low < -0.22 && low > -0.31, "{low}");
        // Internal bend damping and swing settling bring hanging strands cleanly to rest.
        assert!(fastest(&all) < 0.05, "{}", fastest(&all));
        assert!(all.strain(0) < 2e-3 && all.strain(1) < 2e-3);
    }
    #[test]
    fn wind_takes_what_hangs_along() {
        let spec = StrandSpec::lace(11, 0.5, false);
        let mut all = Strands::new(&[spec], |_, k| DVec3::Y * (-0.05 * k as f64));
        all.pin(pin(0, 0, 0, Vec3A::ZERO));
        run(&mut all, 6., Vec3A::X * 8., &mut post());
        let end = all.positions(0)[10];
        assert!(end.x > 0.15 && end.y > -0.49, "{end}");
        assert!(end.z.abs() < 1e-3 && all.strain(0) < 5e-3, "{end}");
        let mut way = vec![];
        all.tangents(0, &mut way);
        assert_eq!(way.len(), 11);
        assert!(way.iter().all(|t| (t.length() - 1.).abs() < 1e-5));
        assert!(way[5].x > 0.3, "{}", way[5]);
    }
    #[test]
    fn nothing_goes_into_a_capsule() {
        // Lying along z at 0.3 below the strap, which is held at one end.
        let mut bar = Rig::new(vec![Bone::capsule(
            0,
            DVec3::new(0., -0.3, -0.3),
            DVec3::new(0., -0.3, 0.3),
            0.06,
            0.4,
        )]);
        bar.snap(&[Frame::default()]);
        let spec = StrandSpec::strap(21, 0.8);
        let mut all = Strands::new(&[spec], |_, k| DVec3::new(0.04 * k as f64 - 0.4, 0., 0.));
        let gap = |p: DVec3| ((p - DVec3::new(0., -0.3, 0.)).truncate()).length() - 0.06;
        let least = f64::from(spec.radius);
        for tick in 0..240 {
            all.tick(1. / 60., MOST, G, Vec3A::ZERO, AIR, bar.solids_mut());
            let x = all.positions(0);
            for (k, w) in x.windows(2).enumerate() {
                assert!(gap(w[0]) > least - 1e-4, "{tick}: node {k} {}", gap(w[0]));
                let mid = gap(w[0].lerp(w[1], 0.5));
                assert!(mid > least - 1e-3, "{tick}: after {k} {mid}");
            }
        }
        // It lies over the bar, and friction holds it there.
        assert!(all.positions(0)[10].y > -0.3, "{}", all.positions(0)[10]);
        assert!(all.strain(0) < 5e-3, "{}", all.strain(0));
    }
    #[test]
    fn a_lace_on_a_floor_stays_where_friction_holds_it() {
        let spec = StrandSpec::lace(16, 0.45, false);
        let mut all = Strands::new(&[spec], |_, k| DVec3::new(0.03 * k as f64, 0.01, 0.));
        let mut floor = [Solid::fixed(Form::Floor, DVec3::ZERO)];
        run(&mut all, 2., Vec3A::ZERO, &mut floor);
        let lay = all.positions(0).to_vec();
        assert!(lay.iter().all(|x| x.y > 0.0019 && x.y < 0.0025), "{lay:?}");
        run(&mut all, 2., Vec3A::ZERO, &mut floor);
        let moved = lay.iter().zip(all.positions(0));
        let moved = moved.map(|(a, b)| a.distance(*b)).fold(0., f64::max);
        assert!(moved < 2e-3, "{moved}");
    }
    #[test]
    fn a_boot_that_stomps_does_not_stretch_its_lace() {
        let boot = |t: f64| {
            let turn = std::f64::consts::TAU * 3. * t;
            [Frame {
                at: DVec3::new(0.3 * t, 0.15 * turn.sin().abs(), 0.),
                turn: DQuat::from_rotation_z(0.4 * turn.sin()),
            }]
        };
        for hz in [15, 60, 240] {
            let mut rig = Rig::new(vec![Bone::capsule(
                0,
                DVec3::new(-0.08, 0., 0.),
                DVec3::new(0.08, 0., 0.),
                0.05,
                0.4,
            )]);
            rig.snap(&boot(0.));
            let specs = [
                StrandSpec::lace(12, 0.25, false),
                StrandSpec::lace(16, 0.3, true),
            ];
            // Both hang from the top of the boot.
            let top = DVec3::new(0., 0.052, 0.);
            let mut all = Strands::new(&specs, |s, k| {
                if s == 0 {
                    let out = 0.25 / 11. * k as f64;
                    top + DVec3::new(0., 0., out)
                } else {
                    let a = std::f64::consts::TAU * k as f64 / 16.;
                    let r = 0.3 / std::f64::consts::TAU;
                    top + DVec3::new(r * a.sin(), r * (1. - a.cos()), 0.)
                }
            });
            let (mid, turn) = rig.bone_world_pose(&boot(0.), 0);
            let arm = (turn.inverse() * (top - mid)).as_vec3a();
            all.pin(pin(0, 0, 0, arm));
            all.pin(pin(1, 0, 0, arm));
            let dt = 1. / hz as f32;
            let mut worst = 0f64;
            for tick in 1..=3 * hz {
                let frames = boot(f64::from(tick) / f64::from(hz));
                let solids = rig.advance(&frames, dt);
                all.tick(dt, MOST, G, Vec3A::ZERO, AIR, solids);
                for s in 0..2 {
                    assert!(all.positions(s).iter().all(|x| x.is_finite()), "{hz}");
                    worst = worst.max(all.strain(s));
                }
                let (mid, turn) = rig.bone_world_pose(&frames, 0);
                // No node is in the boot, but the ones that are held on it.
                let boot = &rig.bones()[0];
                for (s, spec) in specs.iter().enumerate() {
                    for x in &all.positions(s)[1..] {
                        let own = (turn.inverse() * (*x - mid)).as_vec3a();
                        let gap = boot.form.gap(own, spec.radius).0;
                        assert!(gap > spec.radius - 5e-4, "{hz} {tick}: {s} {gap}");
                    }
                }
                let held = mid + turn * arm.as_dvec3();
                assert!(all.positions(0)[0].distance(held) < 1e-4, "{hz} {tick}");
            }
            assert!(worst < 0.03, "{hz} Hz: {worst}");
            assert!(fastest(&all) < 20., "{hz} Hz: {}", fastest(&all));
        }
    }
    #[test]
    fn what_is_put_elsewhere_is_not_stretched() {
        let mut all = hung();
        let mut solids = post();
        run(&mut all, 2., Vec3A::ZERO, &mut solids);
        let shape: Vec<DVec3> = all.positions(1).to_vec();
        let by = DVec3::new(1000., 5., -300.);
        let turn = DQuat::from_rotation_y(1.3);
        all.transform(by, turn, DVec3::ZERO);
        all.reset_motion();
        solids[0].at = by;
        all.tick(1. / 60., MOST, G, Vec3A::ZERO, AIR, &mut solids);
        assert!(all.strain(0) < 2e-3 && all.strain(1) < 2e-3);
        assert!(fastest(&all) < 0.5, "{}", fastest(&all));
        for (a, b) in shape.iter().zip(all.positions(1)) {
            assert!((turn * *a + by).distance(*b) < 0.01, "{a} {b}");
        }
        // A new origin changes nothing but the numbers.
        let was = all.positions(0).to_vec();
        all.rebase(-by);
        assert!(was.iter().zip(all.positions(0)).all(|(a, b)| *a - by == *b));
    }
    #[test]
    fn no_time_changes_nothing() {
        let mut all = hung();
        let was = all.x.clone();
        for dt in [0., -1., f32::NAN, f32::INFINITY] {
            all.tick(dt, MOST, G, Vec3A::X, AIR, &mut post());
        }
        assert_eq!(was, all.x);
        // And without a longest step there still is one.
        all.tick(1. / 60., 0., G, Vec3A::ZERO, AIR, &mut post());
        assert!(all.x.iter().all(|x| x.is_finite()) && all.x != was);
        assert_eq!(all.count(), 2);
    }
    #[test]
    fn chains_and_rings_solve_their_equations() {
        let at = |i: usize| {
            let a = i as f64;
            DVec3::new((a * 2.1).sin(), (a * 1.3).cos(), 0.4).normalize()
        };
        let diag: [DMat3; 5] = std::array::from_fn(|i| DMat3::IDENTITY * 6. + outer(at(i)));
        let mut off: [DMat3; 5] = std::array::from_fn(|i| outer(at(i + 7)) * -1.5);
        let right: [DVec3; 5] = std::array::from_fn(|i| at(i + 3) * (i as f64 + 1.));
        off[4] = DMat3::ZERO;
        let hold = outer(at(9)) * 4. + DMat3::IDENTITY;
        for (joined, free) in [(false, [0.; 2]), (true, [1., 1.]), (true, [0., 1.])] {
            let mut room = [[DMat3::ZERO; 5]; 3];
            let [a, b, c] = &mut room;
            let mut x = right;
            let ring = joined.then_some((hold, free));
            solve_blocks(&diag, &off, [a, b, c], ring, &mut x);
            for i in 0..5 {
                let mut got = diag[i] * x[i];
                if i > 0 {
                    got += off[i - 1].transpose() * x[i - 1];
                }
                if i < 4 {
                    got += off[i] * x[i + 1];
                }
                let over = hold * (x[0] * free[0] - x[4] * free[1]);
                if joined && i == 0 {
                    got += over * free[0];
                }
                if joined && i == 4 {
                    got -= over * free[1];
                }
                assert!((got - right[i]).length() < 1e-9, "{free:?} {i}: {got}");
            }
        }
    }
    #[test]
    fn wet_lace_hangs_heavier_and_deflects_less_in_crosswind() {
        let lace = StrandSpec::lace(11, 0.4, false);
        let strap = StrandSpec::strap(9, 0.32);
        assert!((strap.water_hold - 0.15).abs() < 1e-6);
        assert!((lace.water_hold - 1.8).abs() < 1e-6);

        let mut dry = Strands::new(&[lace], |_, k| DVec3::Y * (-0.04 * k as f64));
        let mut wet = Strands::new(&[lace], |_, k| DVec3::Y * (-0.04 * k as f64));
        dry.pin(pin(0, 0, 0, Vec3A::ZERO));
        wet.pin(pin(0, 0, 0, Vec3A::ZERO));
        wet.soak(0, 1.5); // Clamps to 1.0.
        assert!(dry.wetness(0).iter().all(|&w| w == 0.));
        assert!(wet.wetness(0).iter().all(|&w| (w - 1.).abs() < 1e-6));
        assert_eq!(wet.light[0], 0.);

        let wind = Vec3A::X * 8.;
        run(&mut dry, 6., wind, &mut post());
        run(&mut wet, 6., wind, &mut post());

        let dry_tip = dry.positions(0)[10];
        let wet_tip = wet.positions(0)[10];
        assert!(
            wet_tip.x < dry_tip.x * 0.8 && wet_tip.y < dry_tip.y - 0.05,
            "wet {wet_tip} should deflect less and hang lower than dry {dry_tip}"
        );
        // Partial node wetting clamps and updates inverse mass.
        dry.set_wet(0, 5, 0.5);
        assert!((dry.wetness(0)[5] - 0.5).abs() < 1e-6);
        dry.set_wet(0, 5, -1.);
        assert_eq!(dry.wetness(0)[5], 0.);
    }
    #[test]
    fn hanging_strap_settles_below_rest_threshold() {
        let spec = StrandSpec::strap(11, 0.4);
        let mut all = Strands::new(&[spec], |_, k| DVec3::X * (0.04 * k as f64));
        all.pin(pin(0, 0, 0, Vec3A::ZERO));
        run(&mut all, 12., Vec3A::ZERO, &mut post());
        let tip = all.positions(0)[10];
        assert!(tip.y < -0.39 && tip.x.abs() < 0.03, "{tip}");
        assert!(
            fastest(&all) < 0.05,
            "strap still moving: {}",
            fastest(&all)
        );
    }
    #[test]
    fn pin_blended_tracks_weighted_midpoint_of_two_moving_bones() {
        let mut rig = Rig::from_capsules(
            [
                (0, DVec3::ZERO, DVec3::Y * 0.4, 0.06),
                (1, DVec3::ZERO, DVec3::Y * 0.4, 0.06),
            ],
            0.3,
        );
        let frames_at = |t: f64| {
            [
                Frame {
                    at: DVec3::new(-0.3 + 0.4 * t, 1.0, 0.),
                    turn: DQuat::from_rotation_z(0.5 * t),
                },
                Frame {
                    at: DVec3::new(0.3 - 0.2 * t, 1.1 + 0.1 * t, 0.2 * t),
                    turn: DQuat::from_rotation_y(-0.8 * t),
                },
            ]
        };
        let f0 = frames_at(0.);
        rig.snap(&f0);
        let arm_a = Vec3A::new(0.05, 0.1, 0.);
        let arm_b = Vec3A::new(-0.04, 0.05, 0.03);
        let weights = [0.0f32, 0.5, 1.0];
        let specs = [StrandSpec::strap(6, 0.25); 3];
        let mut all = Strands::new(&specs, |s, k| {
            let anchor = rig.blended_point(&f0, 0, arm_a, 1, arm_b, weights[s]);
            anchor - DVec3::Y * (0.05 * k as f64)
        });
        for (s, &w) in weights.iter().enumerate() {
            all.pin_blended(s, 0, (0, arm_a), (1, arm_b), w);
        }
        let dt = 1. / 60.;
        for tick in 1..=60 {
            let t = f64::from(tick) / 60.;
            let frames = frames_at(t);
            let solids = rig.advance(&frames, dt);
            all.tick(dt, MOST, G, Vec3A::ZERO, AIR, solids);
            for (s, &w) in weights.iter().enumerate() {
                let expected = rig.blended_point(&frames, 0, arm_a, 1, arm_b, w);
                let err = all.positions(s)[0].distance(expected);
                assert!(err < 1e-4, "tick {tick} weight {w}: err {err}");
            }
        }
    }
    #[test]
    fn revision_advances_on_state_mutations() {
        let mut all = hung();
        let r0 = all.revision();
        // Invalid dt leaves revision unchanged.
        all.tick(0., MOST, G, Vec3A::ZERO, AIR, &mut post());
        all.tick(f32::NAN, MOST, G, Vec3A::ZERO, AIR, &mut post());
        assert_eq!(all.revision(), r0);

        all.tick(1. / 60., MOST, G, Vec3A::ZERO, AIR, &mut post());
        let r1 = all.revision();
        assert!(r1 > r0);

        all.soak(0, 0.8);
        let r2 = all.revision();
        assert!(r2 > r1);

        all.set_wet(1, 2, 0.4);
        let r3 = all.revision();
        assert!(r3 > r2);

        all.transform(DVec3::X, DQuat::IDENTITY, DVec3::ZERO);
        let r4 = all.revision();
        assert!(r4 > r3);

        all.rebase(DVec3::Y);
        assert!(all.revision() > r4);
    }
}
