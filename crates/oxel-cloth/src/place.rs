//! Cloths in a world: one system in the ticks of a [`Domain`], right after its
//! bodies.
use crate::{Cloth, Form, Net, Pin, Relief, Solid};
use glam::{DMat3, DQuat, DVec3, Vec3A};
use oxel_bodies::{Bodies, Shape, rapier};
use oxel_ground::{CELL, Domain, FLOOR, Land, Location};
use oxel_systems::{
    Air, Body, Field, Io, Keep, Look, Next, Port, Ports, Push, Slot, Span, Step, Store, Tape, Vec3,
    Wires,
};
use std::{collections::BTreeMap, sync::Arc};

/// Up to which step cloth is itself, s. A drape over a ball holds up to 1/60, one
/// over a box up to 1/120, a pile needs this. Any tick is split into such steps.
pub const MOST: f32 = 1. / 240.;
/// How far around a cloth ground and bodies are looked up, m.
const ROOM: f64 = 0.5;
/// How often cloth that sleeps looks whether the wind has changed, s.
const GUST: f64 = 0.25;

/// The cloths of one [`Domain`]. Clones speak of the same ones.
///
/// ```
/// use glam::DVec3;
/// use oxel_ground::{Column, Domain, Location};
/// use oxel_bodies::{Bodies, Pose, Shape, Solid};
/// use oxel_cloth::{Cloth, Clothes, Fabric, Sheet, Weave};
///
/// let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2., -2.], [2., 2.]]);
/// let (bodies, clothes) = (Bodies::join(&mut world), Clothes::join(&mut world));
/// let wood = Solid::new(Shape::cuboid([0.3, 0.2, 0.3]), 400.);
/// let chest = bodies.add(&mut world, wood, Pose::at(Location::new(0., 0.2, 0.)));
/// clothes.lie_on(&mut world, &bodies, chest);
/// let canvas = Fabric::canvas();
/// let cut = Weave::new(Sheet::rectangle([17, 17], 0.08, &canvas), canvas);
/// let sheet = Cloth::new(cut, |p| DVec3::new(p.x, 0.45, p.y));
/// let sheet = clothes.add(&mut world, sheet, Location::ZERO);
/// for _ in 0..90 {
///     world.step_empty(1. / 60., Location::ZERO);
/// }
/// let edge = clothes.see(&world, sheet, |cloth, _| cloth.x[0]).unwrap();
/// assert!(edge.y < 0.2 && edge.y > 0.);
/// ```
#[derive(Clone)]
pub struct Clothes {
    yard: Port<Yard>,
    ports: Ports,
}

/// What a point of a cloth is tied to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    /// A place on a body, in its own axes from its centre of mass.
    Body(Slot, Vec3),
    /// A peg in the ground, a post, a wall.
    Place(Location),
}

#[derive(Default)]
struct Yard {
    cloths: Store<Laid>,
    bodies: BTreeMap<Slot, Vec<Part>>,
}
impl Keep for Yard {
    fn keep(&mut self, _: &mut Tape) {
        panic!("the cloths of a Domain cannot be saved yet")
    }
}
/// One form of a body, from its centre of mass in its own axes.
struct Part {
    form: Form,
    at: DVec3,
    turn: DQuat,
    grip: f32,
}
/// N s and N m s about its centre of mass, and how the body went and turned before.
#[derive(Default)]
struct Gave {
    speed: DVec3,
    spin: DVec3,
    push: DVec3,
    twist: DVec3,
}
/// A form of a body, or the ground.
type Whose = Option<(Slot, usize)>;

struct Laid {
    cloth: Cloth,
    /// From where its places are told.
    home: Location,
    /// What its pins hold on to, in their order, and what the pins count in.
    tied: Vec<Whose>,
    near: Vec<Whose>,
    /// What it gave each body in the last tick.
    gave: BTreeMap<Slot, Gave>,
    /// The ground under it, the tiles it lies on and their last change.
    relief: Arc<Relief>,
    read: Vec<([i128; 2], u64)>,
    /// The box around all points.
    low: DVec3,
    high: DVec3,
}

impl Clothes {
    /// Let a world have cloths. Do it once, and after [`Bodies::join`].
    ///
    /// # Panics
    /// If it has them already.
    pub fn join(world: &mut Domain) -> Self {
        let (ports, ground) = (world.ports(), world.ground());
        let graph = world.graph_mut();
        let yard = graph.port("clothes", "", Yard::default());
        // Before the bodies and any externally driven bodies, so they get in this tick what
        // the cloth gives them.
        graph.add("cloth", Step::new(0), |w| {
            w.rank(Domain::TOUCH - 1);
            system(w, &yard, &ports, &ground)
        });
        Self { yard, ports }
    }
    /// Lay a cloth into the world. Its places are told from `home`.
    pub fn add(&self, world: &mut Domain, cloth: Cloth, home: Location) -> Slot {
        assert!(
            cloth.x.iter().all(|x| x.is_finite()),
            "a cloth that is nowhere"
        );
        let relief = Arc::new(Relief {
            corner: [0.; 2],
            cell: CELL as f32,
            wide: 2,
            heights: vec![0.; 4],
        });
        let mut laid = Laid {
            cloth,
            home,
            tied: vec![],
            near: vec![],
            gave: BTreeMap::new(),
            relief,
            read: vec![],
            low: DVec3::ZERO,
            high: DVec3::ZERO,
        };
        laid.measure();
        world.graph_mut().edit(&self.yard).cloths.add(laid)
    }
    /// Take it out of the world.
    pub fn remove(&self, world: &mut Domain, cloth: Slot) -> Option<Cloth> {
        world
            .graph_mut()
            .edit(&self.yard)
            .cloths
            .remove(cloth)
            .map(|l| l.cloth)
    }
    /// Let cloths touch a body of `bodies`.
    pub fn lie_on(&self, world: &mut Domain, bodies: &Bodies, body: Slot) {
        let solid = bodies.solid(world, body).expect("a body that is there");
        let com = solid.centre_of_mass();
        self.meet(world, body, &solid, com);
    }
    /// Let cloths touch a body that another system moves (such as a vehicle). `com`
    /// is its centre of mass in the axes of the solid.
    pub fn meet(&self, world: &mut Domain, body: Slot, solid: &oxel_bodies::Solid, com: Vec3) {
        let touch = solid.parts.iter().filter(|p| p.touches);
        let parts = touch.map(|p| {
            let (form, off) = form(&p.shape);
            let turn = DQuat::from_array(p.turn);
            let at = DVec3::from_array(p.at) - DVec3::from_array(com) + turn * off;
            Part {
                form,
                at,
                turn,
                grip: solid.friction as f32,
            }
        });
        let parts = parts.collect();
        world
            .graph_mut()
            .edit(&self.yard)
            .bodies
            .insert(body, parts);
    }
    /// Tie a point of a cloth to something, with a cord of so many metres or, with
    /// 0, by a hook in an eyelet, that tears at `strength` N. The answer is its
    /// place among [`Cloth::pins`].
    pub fn tie(
        &self,
        world: &mut Domain,
        cloth: Slot,
        point: usize,
        to: To,
        cord: f32,
        strength: f32,
    ) -> usize {
        let mut yard = world.graph_mut().edit(&self.yard);
        let Yard { cloths, bodies } = &mut *yard;
        let laid = cloths.get_mut(cloth).expect("a cloth that is there");
        let (whose, arm) = match to {
            To::Place(at) => (None, DVec3::from_array(at.relative_to(laid.home))),
            To::Body(body, own) => {
                let (own, parts) = (
                    DVec3::from_array(own),
                    bodies.get(&body).map_or(&[][..], |p| p),
                );
                let gap = |p: &Part| {
                    p.form
                        .gap((p.turn.inverse() * (own - p.at)).as_vec3a(), 0.)
                        .0
                };
                let near =
                    (0..parts.len()).min_by(|a, b| gap(&parts[*a]).total_cmp(&gap(&parts[*b])));
                let near =
                    near.expect("cloths have to `meet` a body before something is tied to it");
                (
                    Some((body, near)),
                    parts[near].turn.inverse() * (own - parts[near].at),
                )
            }
        };
        laid.tied.push(whose);
        laid.cloth.pins.push(
            Pin::new(point, 0, arm.as_vec3a())
                .cord(cord)
                .tears(strength),
        );
        laid.cloth.wake();
        laid.tied.len() - 1
    }
    /// Look at a cloth and from where its places are told.
    pub fn see<R>(
        &self,
        world: &Domain,
        cloth: Slot,
        with: impl FnOnce(&Cloth, Location) -> R,
    ) -> Option<R> {
        world
            .graph()
            .look(&self.yard)
            .cloths
            .get(cloth)
            .map(|l| with(&l.cloth, l.home))
    }
    /// Change it between two ticks: untie a pin, wet it.
    pub fn edit<R>(
        &self,
        world: &mut Domain,
        cloth: Slot,
        with: impl FnOnce(&mut Cloth) -> R,
    ) -> Option<R> {
        let mut yard = world.graph_mut().edit(&self.yard);
        let laid = yard.cloths.get_mut(cloth)?;
        laid.cloth.wake();
        Some(with(&mut laid.cloth))
    }
    /// Places and normals of a net over a cloth, told from the answer.
    pub fn lay(
        &self,
        world: &Domain,
        cloth: Slot,
        net: &Net,
        places: &mut Vec<Vec3A>,
        normals: &mut Vec<Vec3A>,
    ) -> Option<Location> {
        self.see(world, cloth, |c, home| {
            home.translated(net.lay(c, 0., places, normals).to_array())
        })
    }
    /// The ports of its world.
    pub fn ports(&self) -> &Ports {
        &self.ports
    }
}
/// 1/(kg m²) along the axes of the world.
fn loose(body: &Body) -> DMat3 {
    let turns = |i: usize| DVec3::from_array([3, 4, 5].map(|k| body.mobility[k][i]));
    DMat3::from_cols(turns(3), turns(4), turns(5))
}
/// A form as cloth meets it, and how far its middle is from the origin of the
/// shape.
fn form(shape: &Shape) -> (Form, DVec3) {
    let form = match shape {
        Shape::Ball { radius } => Form::Ball(*radius as f32),
        Shape::Cuboid { half } => Form::Box(DVec3::from_array(*half).as_vec3a()),
        Shape::Cylinder { radius, half } => Form::Cylinder(*radius as f32, *half as f32),
        Shape::Capsule { radius, half } => Form::Capsule(*radius as f32, *half as f32),
        Shape::Hull { points } => {
            let all: Vec<DVec3> = points.iter().map(|p| DVec3::from_array(*p)).collect();
            let mid = all.iter().sum::<DVec3>() / all.len() as f64;
            let own: Vec<_> = all
                .iter()
                .map(|p| rapier::math::Vector::from_array((*p - mid).to_array()))
                .collect();
            let hull = rapier::parry::shape::ConvexPolyhedron::from_convex_hull(&own)
                .expect("a hull with a volume");
            let corners: Vec<Vec3A> = hull
                .points()
                .iter()
                .map(|p| DVec3::from_array(p.to_array()).as_vec3a())
                .collect();
            let sides = hull.faces().iter().map(|f| {
                let n = DVec3::from_array(f.normal.to_array()).as_vec3a();
                (n, corners.iter().map(|c| n.dot(*c)).fold(0., f32::max))
            });
            return (Form::Hull(sides.collect(), corners), mid);
        }
    };
    (form, DVec3::ZERO)
}

impl Laid {
    fn measure(&mut self) {
        (self.low, self.high) = (DVec3::MAX, DVec3::MIN);
        let there = (0..self.cloth.x.len()).filter(|k| self.cloth.weave.area[*k] > 0.);
        for x in there.map(|k| self.cloth.x[k]) {
            (self.low, self.high) = (self.low.min(x), self.high.max(x));
        }
    }
    /// Read the ground again where it changed or where the cloth has left what is
    /// known of it.
    fn look_down(&mut self, land: &Land) {
        const SIDE: i128 = FLOOR as i128 - 1;
        let first = |at: DVec3| {
            self.home
                .translated([at.x - 0.5 * CELL, 0., at.z - 0.5 * CELL])
                .cell
        };
        let (low, high) = (first(self.low), first(self.high).map(|c| c + 1));
        let r = &self.relief;
        let size = [r.wide as i128, (r.heights.len() / r.wide) as i128];
        // The first cell that is known, from the corner of the relief.
        let known = first(DVec3::new(
            r.corner[0] as f64 + 0.25 * CELL,
            0.,
            r.corner[1] as f64 + 0.25 * CELL,
        ));
        let inside = (0..2).all(|k| known[k] <= low[k] && high[k] < known[k] + size[k]);
        if inside
            && !self.read.is_empty()
            && self
                .read
                .iter()
                .all(|(tile, stamp)| land.stamp(*tile) == *stamp)
        {
            return;
        }
        let more = (ROOM / CELL).ceil() as i128;
        let (low, high) = (low.map(|c| c - more), high.map(|c| c + more));
        let (a, b) = (
            low.map(|c| c.div_euclid(SIDE)),
            high.map(|c| c.div_euclid(SIDE)),
        );
        let tiles = (a[0]..=b[0]).flat_map(|x| (a[1]..=b[1]).map(move |z| [x, z]));
        self.read = tiles.map(|t| (t, land.stamp(t))).collect();
        let corner = Location::at_cell(low[0], low[1]).relative_to(self.home);
        let height = self.home.local[1];
        let cells = (low[1]..=high[1]).flat_map(|z| (low[0]..=high[0]).map(move |x| [x, z]));
        let relief = Relief {
            corner: [0, 2].map(|k| (corner[k] + 0.5 * CELL) as f32),
            cell: CELL as f32,
            wide: (high[0] - low[0] + 1) as usize,
            heights: cells.map(|c| (land.bed(c) - height) as f32).collect(),
        };
        if relief != *self.relief {
            self.relief = Arc::new(relief);
            self.cloth.wake();
        }
    }
    /// Along each axis of the world the part of its weight and of the pushes of the cloth
    /// that makes a body faster, and the same for its turns. All of it does in the air, and
    /// nothing where it stands on something. What slides is in between. What it did in the
    /// last tick tells which, as the body has not had its turn yet.
    fn yields(&self, slot: Slot, body: &Body, reach: f64) -> [DVec3; 2] {
        let three = |of: &[f64]| DVec3::from_slice(&of[..3]);
        let (free, now, spin) = (
            three(&body.free),
            three(&body.twist),
            three(&body.twist[3..]),
        );
        let Some(gave) = self.gave.get(&slot) else {
            let falls = now.length() > 0.05;
            return [if falls { DVec3::ONE } else { DVec3::ZERO }; 2];
        };
        // What hangs in a sheet is pulled down as much as up. Then the little that is left
        // says nothing, and less than a twentieth of `all` counts as nothing.
        let part = |went: DVec3, pushed: DVec3, all: DVec3| {
            let least = (0.05 * all).powf(2.) + 1e-12;
            ((went * pushed + least) / (pushed * pushed + least)).clamp(DVec3::ZERO, DVec3::ONE)
        };
        let (push, loose) = (gave.push * body.mobility[0][0], loose(body));
        let arm = DVec3::splat(gave.push.length() * reach);
        let all = DMat3::from_cols(loose.x_axis.abs(), loose.y_axis.abs(), loose.z_axis.abs());
        [
            part(now - gave.speed, free + push, free.abs() + push.abs()),
            part(spin - gave.spin, loose * gave.twist, all * arm),
        ]
    }
    /// The ground and all parts of bodies close by, as they go through this tick,
    /// and for each its body and the arm from the centre of mass of that.
    fn gather(
        &mut self,
        bodies: &BTreeMap<Slot, Vec<Part>>,
        look: &Look<Body>,
        over: Span,
    ) -> (Vec<Solid>, Vec<(Body, Vec3A)>) {
        let before = std::mem::replace(&mut self.near, vec![None]);
        let mut solids = vec![Solid {
            grip: 0.4,
            ..Solid::fixed(Form::Relief(self.relief.clone()), DVec3::ZERO)
        }];
        let mut whose = vec![(Body::default(), Vec3A::ZERO)];
        let (mid, round) = (
            0.5 * (self.low + self.high),
            0.5 * self.low.distance(self.high),
        );
        for (&slot, parts) in bodies {
            let (Some(from), Some(mut to)) =
                (look.at(slot, 0, over.from), look.at(slot, 0, over.to))
            else {
                continue;
            };
            let hooked = self.tied.iter().any(|t| t.is_some_and(|t| t.0 == slot));
            let place = |b: &Body| DVec3::from_array(b.at.relative_to(self.home));
            let (a, b) = (place(&from), place(&to));
            let far = |p: &Part| p.at.length() + p.form.reach() as f64;
            let reach = parts.iter().map(far).fold(0., f64::max);
            if !hooked && a.distance(mid).min(b.distance(mid)) > round + reach + ROOM {
                continue;
            }
            let faces = [from, to].map(|b| DQuat::from_array(b.turn).normalize());
            let (six, dt) = (to.twist, over.dt());
            // An externally driven body has already had its turn, so its motion is known.
            // It feels the cloth in the next tick, and what is held too firmly would be
            // shaken by that. A free body goes on from where it is and gives way at once.
            let known = from.at != to.at || from.turn != to.turn;
            // Whatever is put somewhere else did not go there.
            let known = known && a.distance(b) < 100. * dt;
            let (speed, spin) = if known {
                let turned = faces[1] * faces[0].inverse();
                let spin = if turned.w < 0. { -turned } else { turned }.to_scaled_axis() / dt;
                ((b - a) / dt, spin)
            } else {
                (DVec3::from_slice(&six[..3]), DVec3::from_slice(&six[3..]))
            };
            let (at, turn) = if known { (a, faces[0]) } else { (b, faces[1]) };
            let [moves, turns] = self.yields(slot, &to, reach);
            // It tells of the last tick, and this one may be longer.
            if self.cloth.last > 0. {
                to.free = to.free.map(|v| v * dt / f64::from(self.cloth.last));
            }
            let light = (0..3).map(|k| to.mobility[k][k]).fold(0., f64::max);
            for (k, p) in parts.iter().enumerate() {
                let arm = turn * p.at;
                let mut s = Solid {
                    turn: turn * p.turn,
                    speed: (speed + spin.cross(arm)).as_vec3a(),
                    spin: spin.as_vec3a(),
                    grip: p.grip,
                    ..Solid::fixed(p.form.clone(), at + arm)
                };
                if known {
                    s.firm = (0.1 / (light.max(1e-9) * dt * dt)) as f32;
                } else {
                    s.light = (moves * light).as_vec3a();
                    s.fall = (moves * DVec3::from_slice(&to.free[..3]) / dt).as_vec3a();
                    // One of several forms does not know how the others turn it.
                    if parts.len() == 1 && arm.length() < 1e-3 {
                        let part = DMat3::from_diagonal(turns.map(f64::sqrt));
                        s.loose = (part * loose(&to) * part).as_mat3().into();
                    }
                }
                solids.push(s);
                self.near.push(Some((slot, k)));
                whose.push((to, arm.as_vec3a()));
            }
        }
        if before != self.near {
            let now = |of: &Option<_>| self.near.iter().position(|n| n == of);
            self.cloth
                .renumber(&before.iter().map(now).collect::<Vec<_>>());
        }
        for (pin, tied) in self.cloth.pins.iter_mut().zip(&self.tied) {
            let Some(k) = self.near.iter().position(|n| n == tied) else {
                (pin.solid, pin.torn) = (0, true);
                continue;
            };
            pin.solid = k;
        }
        (solids, whose)
    }
    /// The air at some points, and between them what lies between.
    fn blow(&mut self, air: &Field<Air>, over: Span) -> bool {
        let c = &mut self.cloth;
        let [nu, nv] = c.weave.sheet.size;
        let every = ((nu.max(nv) - 1) / 8).max(1);
        let [wide, rows] = [nu, nv].map(|n| (n - 1).div_ceil(every) + 1);
        let mid = c.middle();
        let mut some = Vec::with_capacity(wide * rows);
        for j in 0..rows {
            for i in 0..wide {
                let k = c.weave.at((i * every).min(nu - 1), (j * every).min(nv - 1));
                let x = if c.weave.area[k] > 0. { c.x[k] } else { mid };
                let above = self.relief.gap(x.as_vec3a()).0.max(0.) as f64;
                some.push(air.at(self.home.translated(x.to_array()), above, over.from));
            }
        }
        c.air.density = some[some.len() / 2].density() as f32;
        for j in 0..nv {
            for i in 0..nu {
                let ((a, s), (b, t)) = (
                    (i / every, (i % every) as f64),
                    (j / every, (j % every) as f64),
                );
                let (s, t) = (s / every as f64, t / every as f64);
                let at = |i: usize, j: usize| {
                    DVec3::from_array(some[j.min(rows - 1) * wide + i.min(wide - 1)].wind)
                };
                let low = at(a, b).lerp(at(a + 1, b), s);
                let k = c.weave.at(i, j);
                c.air.wind.set(
                    k,
                    low.lerp(at(a, b + 1).lerp(at(a + 1, b + 1), s), t)
                        .as_vec3a(),
                );
            }
        }
        some.iter().any(|a| a.wind != [0.; 3])
    }
    /// Far from where its places are told from, f64 runs out as well.
    fn rebase(&mut self) {
        let mid = self.cloth.middle();
        if mid.length() < 64. {
            return;
        }
        let home = self.home.translated(mid.to_array());
        let by = DVec3::from_array(self.home.relative_to(home));
        self.cloth.shift(by);
        for (pin, _) in self
            .cloth
            .pins
            .iter_mut()
            .zip(&self.tied)
            .filter(|(_, t)| t.is_none())
        {
            pin.arm += by.as_vec3a();
        }
        self.home = home;
        self.read.clear();
        self.measure();
    }
}

/// The turn of all cloths.
fn system(
    w: &mut Wires,
    yard: &Port<Yard>,
    ports: &Ports,
    ground: &Port<Land>,
) -> impl FnMut(&Io, Span) -> Next + Send + use<> {
    let yard = w.writes(yard);
    let (look, air, gravity) = (
        w.reads(&ports.bodies),
        w.reads(&ports.air),
        w.reads(&ports.gravity),
    );
    // Ground alone wakes nobody. It moves where something moves, and that does.
    let (land, pushes) = (
        w.senses(ground, |_| false, |_, _| false),
        w.gives(&ports.pushes),
    );
    move |io, over| {
        let mut yard = io.write(&yard);
        let (land, look, air, gravity) = (
            io.read(&land),
            io.read(&look),
            io.read(&air),
            io.read(&gravity),
        );
        let Yard { cloths, bodies } = &mut *yard;
        bodies.retain(|slot, _| look.last(*slot).is_some());
        let (mut still, mut windy) = (true, false);
        let slots: Vec<Slot> = cloths.iter().map(|c| c.0).collect();
        for slot in slots {
            let laid = cloths.get_mut(slot).expect("a cloth that is there");
            laid.look_down(&land);
            windy |= laid.blow(&air, over);
            let (mut solids, whose) = laid.gather(bodies, &look, over);
            let place = laid.home.translated(laid.cloth.middle().to_array());
            let g = DVec3::from_array(gravity.at(place, 0., over.from)).as_vec3a();
            laid.cloth.tick(over.dt() as f32, MOST, g, &mut solids);
            let rests = laid.cloth.rests();
            still &= rests;
            laid.gave.clear();
            for ((s, (body, arm)), near) in solids.iter().zip(&whose).zip(&laid.near) {
                let Some((to, _)) = near else { continue };
                let gave = laid.gave.entry(*to).or_default();
                gave.speed = DVec3::from_slice(&body.twist[..3]);
                gave.spin = DVec3::from_slice(&body.twist[3..]);
                gave.push += s.push.as_dvec3();
                gave.twist += (s.twist + arm.cross(s.push)).as_dvec3();
            }
            for ((s, (body, arm)), near) in solids.iter().zip(&whose).zip(&laid.near) {
                let Some((to, _)) = near else { continue };
                // What sleeps under a cloth that sleeps is left alone, and what is about to
                // as well. But what the cloth helps to bear would sink.
                let slow = s.speed.length() + s.spin.length() < 0.01;
                let free = DVec3::from_slice(&body.free[..3]);
                let up = laid.gave[to].push.dot(free) * body.mobility[0][0];
                let hangs = up < -0.03 * free.length_squared();
                if s.push == Vec3A::ZERO || rests && slow && !hangs {
                    continue;
                }
                let twist = s.twist + arm.cross(s.push);
                let six = [s.push.x, s.push.y, s.push.z, twist.x, twist.y, twist.z].map(f64::from);
                io.give(&pushes).give(
                    *to,
                    0,
                    Push {
                        axes: body.at.chart,
                        six,
                    },
                    over,
                );
            }
            if !rests {
                laid.measure();
                laid.rebase();
            }
        }
        match (still, windy) {
            (false, _) => Next::Again,
            (true, true) => Next::At(over.to.after(GUST)),
            (true, false) => Next::Sleep,
        }
    }
}
